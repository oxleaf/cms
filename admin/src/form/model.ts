// The leaf form: TanStack Form holds the values, this module the rest of the model (the document
// the edits are based on, dirty tracking, problems and when they show, the save machine and the
// local backup). Every form of the admin is built here.

import { FormApi, useForm } from "@tanstack/react-form";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { AdminData } from "../data/client";
import { AdminError, fieldProblems } from "../data/errors";
import { contentTypeOf, type SchemaDescription } from "../data/schema";
import { extractReferences } from "../preview/refs";
import { equal } from "../lib/equal";
import { BACKUP_INTERVAL_MS } from "../lib/timing";
import type { BackupKey, BackupRecord, BackupStore } from "./backup";
import { newUid } from "./blocks/ops";
import { writtenFields } from "./known";
import { awaitsPoster, forgottenVideos, withPosters } from "./posters";
import { formatFieldPath, isSlugPath, parseFieldPath, toFormName } from "./paths";
import { addToRefStore, createRefStore, type RefSeed, type RefStore } from "./refs";
import type { FieldPath, LeafFormValues, Problem, Tier } from "./types";
import { slugify } from "./slug";
import { validate } from "./validation";

export type { FieldPath, Fields, LeafFormValues, PathSegment, Problem } from "./types";
export { SLUG_PATH } from "./types";

export type SaveState =
  | { phase: "idle" }
  | { phase: "dirty" }
  | { phase: "saving"; automatic: boolean }
  | { phase: "saved"; at: string }
  | { phase: "failed" };

/** Which tiers of problems show without a blur: raised by a failed save or publish attempt. */
export type RevealLevel = "none" | "save" | "publish";

/** The state of a form outside its values, replaced as a whole on every change. */
export interface FormState {
  dirty: boolean;
  save: SaveState;
  reveal: RevealLevel;
  /** The client problems of the current values plus the server problems still standing. */
  problems: readonly Problem[];
  /** The string paths of the fields that lost focus once. */
  blurred: ReadonlySet<string>;
  /** The action whose error summary shows, while it lists something. */
  summary: "save" | "publish" | null;
  /** Grows each time the summary should take focus. */
  summaryFocus: number;
  baseVersion: number | null;
  /**
   * The backup offered for restoring, when the form loaded one. It stays until "Restore" or
   * "Discard"; nothing else writes or deletes it, and the form's own record is kept apart from it.
   */
  offer: BackupRecord | null;
  /** The leaf a create form made; the form then creates nothing more and opens that leaf. */
  created: string | null;
  /** Grows each time the reference store changes. */
  refsVersion: number;
  /** Grows each time a path is revealed (a summary link): its collapsed ancestors expand. */
  revealSeq: number;
  /** The path revealed last. */
  revealed: FieldPath | null;
  /**
   * Grows whenever the base version changes or a save starts: a presence answer sent before it
   * changed is dropped.
   */
  epoch: number;
}

/** Where the form's toasts go. */
export interface FormToasts {
  success(text: string): void;
  error(text: string): void;
  persistent(text: string, retry?: () => void): void;
}

/** The texts of the toasts, so this module needs no translations. */
export interface FormTexts {
  saved: () => string;
  noChanges: () => string;
  saveFailed: () => string;
  denied: () => string;
  created?: () => string;
  /** The toast of a publish, from the output of `PublishLeaf`. */
  published?: (output: Readonly<Record<string, unknown>>) => string;
  /**
   * The persistent toast of a save that sites following this one could not take, in place of
   * `saved`: the output's `sync_skipped`.
   */
  savedSkipped?: (skipped: readonly SkippedSite[]) => string;
}

/** A site that follows the saved site and could not take the save (`sync_skipped`). */
export interface SkippedSite {
  site: string;
  problems: readonly { path: string; key: string; args?: Record<string, unknown>; tier?: string }[];
}

/** The `sync_skipped` of a save's output; empty when the member is absent. */
function skippedOf(output: unknown): SkippedSite[] {
  const list =
    typeof output === "object" && output !== null
      ? (output as Record<string, unknown>)["sync_skipped"]
      : undefined;
  return Array.isArray(list) ? (list as SkippedSite[]) : [];
}

/** What the re-sign-in dialog decides. */
export type ReauthChoice = "retry" | "signOut";

/**
 * What an autosave did: `saved` the draft; found a save in flight (`busy`), a save-blocking
 * problem (`blocked`) or nothing to save (`clean`); or the save `failed`.
 */
export type AutosaveResult = "saved" | "busy" | "blocked" | "clean" | "failed";

export interface LeafFormOptions {
  schema: SchemaDescription;
  contentType: string;
  /** The loaded document. */
  values: LeafFormValues;
  /** The version the document was loaded at; `null` for a new leaf. */
  baseVersion: number | null;
  site: string;
  /** The leaf; `null` or absent for a new leaf. */
  leaf?: string | null;
  /** Where a new leaf is created. */
  parent?: string | null;
  data?: AdminData | null;
  refs?: RefSeed;
  toasts?: FormToasts;
  texts?: Partial<FormTexts>;
  /** Navigates after a new leaf was created. */
  navigate?: (to: string, opts?: { replace?: boolean }) => Promise<void> | void;
  /** Reloads the screen's props after a write. */
  reload?: () => Promise<void> | void;
  /** The re-sign-in flow, after a write answered `unauthenticated`. */
  reauthenticate?: () => Promise<ReauthChoice>;
  /** The conflict flow, after a write answered `stale_version`. */
  onStale?: (error: AdminError) => void;
  /**
   * Takes in a newer version that holds nothing but the images of the form's videos, after a write
   * answered `stale_version`; resolves `true` when it did, and the write runs again.
   */
  absorbNewer?: () => Promise<boolean>;
  /** The conflict flow's banner, after an autosave answered `stale_version`. */
  onStaleAutosave?: (error: AdminError) => void;
  /** The trashed dialog, after a write answered `trashed`. */
  onTrashed?: (error: AdminError) => void;
  /** Reads the session again after `permission_denied`. */
  refreshSession?: () => Promise<void> | void;
  /** The signed-in user, for the backup. */
  user?: string | null;
  /** The local backup; only the form of an existing leaf keeps one. */
  backup?: BackupStore | Promise<BackupStore | null> | null;
  /**
   * Whether a response came from another admin version (the version watcher of 2.8): the schema
   * description may then lack keys the server knows, so the save leaves no key out (5.1 rule 2).
   */
  schemaStale?: () => boolean;
  /** The browser clock. */
  now?: () => Date;
  /** The TanStack Form instance, when a component created it. */
  api?: LeafFormApi;
  /** A new leaf: the slug follows the title until it is edited by hand. */
  followSlug?: boolean;
  /** A new leaf was created, with its identifier. */
  onCreated?: (leaf: string) => void;
}

export type LeafFormApi = FormApi<
  LeafFormValues,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  undefined,
  unknown
>;

const DEFAULT_TEXTS: FormTexts = {
  saved: () => "Changes saved",
  noChanges: () => "No changes to save",
  saveFailed: () => "Couldn't save. Your changes are still here.",
  denied: () => "You don't have permission to do this.",
};

/** The leaf form. */
export interface LeafForm {
  readonly api: LeafFormApi;
  readonly schema: SchemaDescription;
  readonly contentType: string;
  readonly site: string;
  readonly leaf: string | null;
  readonly refs: RefStore;
  readonly values: LeafFormValues;
  readonly base: LeafFormValues;
  readonly baseVersion: number | null;
  readonly dirty: boolean;
  readonly problems: readonly Problem[];
  readonly save: SaveState;
  readonly reveal: RevealLevel;
  getState: () => FormState;
  subscribe: (listener: () => void) => () => void;
  /** Sets the value at a TanStack Form name. */
  setValue(name: string, value: unknown): void;
  /** Appends an item to the array at a TanStack Form name (TanStack Form's array method). */
  pushItem(name: string, item: unknown): void;
  /** The slug edited by hand: on a new leaf it stops following the title. */
  setSlug(slug: string): void;
  /** The value at a TanStack Form name. */
  getValue(name: string): unknown;
  /** A field lost focus. */
  blur(path: FieldPath): void;
  /** "Save" and Mod+S. Resolves `true` when the document was saved. */
  saveNow(): Promise<boolean>;
  /**
   * The submit of a form that dispatches its own action (a resource form): reveals every client
   * problem of both tiers and answers `true` when there is none.
   */
  check(): boolean;
  /** A `validation_failed` answer of that action: its problems show at their fields. */
  refuse(error: AdminError): void;
  /** "Publish" and "Save and publish". Resolves `true` when the leaf was published. */
  publish(): Promise<boolean>;
  /**
   * One autosave of the autosave-and-reload preview: saves a dirty form without a toast, as part of
   * the open autosave run (one is opened when none is), so the saves of a run share one revision.
   * A save-blocking problem is revealed inline and nothing is sent.
   */
  autosave(): Promise<AutosaveResult>;
  /** Ends the open autosave run: the next autosave starts a new one. */
  endAutosaveRun(): void;
  /** An asset this form references was updated (its alt text, say). */
  assetUpdated(asset: string): void;
  /** Runs `listener` with the asset after each `assetUpdated`; returns the function that removes it. */
  onAssetUpdated(listener: (asset: string) => void): () => void;
  /**
   * Runs `action` with the base version after the save of "Save and …" ("Save and schedule…"):
   * validates both tiers and saves a dirty form first, as `publish` does. Resolves `false` when
   * nothing ran.
   */
  saveThen(action: (baseVersion: number) => Promise<void>): Promise<boolean>;
  /** A newer version was loaded: `values = base = loaded`, the save state `idle`. */
  loadDocument(values: LeafFormValues, version: number): void;
  /** Whether a newer version may hold nothing but the image of one of the form's videos. */
  awaitsPoster(): boolean;
  /**
   * Takes in a newer version that holds nothing but the images of the form's videos, and keeps
   * the user's edits; `false` for any other version, which changes nothing.
   */
  takePosters(theirs: LeafFormValues, version: number): boolean;
  /** "Merge changes": the merged values over their document, which becomes the base. */
  mergeWith(values: LeafFormValues, theirs: LeafFormValues, version: number): void;
  /** "Overwrite with mine": their document becomes the base, then the values are saved. */
  overwriteWith(theirs: LeafFormValues, version: number): Promise<boolean>;
  /** "Discard mine": their document is loaded and the form's own backup deleted. */
  discardMine(theirs: LeafFormValues, version: number): void;
  /** The input of the write a save would dispatch. */
  toSaveInput(): Record<string, unknown> & { fields: Record<string, unknown>; slug?: string };
  /** "Restore" on the backup banner. */
  restoreBackup(): void;
  /** "Discard" on the backup banner. */
  discardBackup(): void;
  /**
   * The form is left without saving ("Discard changes" in the leave guard): the form's own backup
   * is deleted and none is written again. The values stay until the screen unmounts.
   */
  discardChanges(): void;
  /** Asks the server for summaries of references the store does not know. */
  resolveRefs(): Promise<void>;
  /** Adds summaries to the reference store (a row a picker returned). */
  addRefs(seed: RefSeed): void;
  /** Expands the collapsed blocks that hold `path` (a summary link opens it). */
  revealPath(path: FieldPath): void;
  /**
   * Runs `flush` before every save and publish, so a control that writes its value later (the
   * rich text editor, once per frame) has written it. Returns a function that removes it.
   */
  beforeSave: (flush: () => void) => () => void;
  /** Resolves once the local backup was looked up (and offered when there is one). */
  ready(): Promise<void>;
  /** Stops timers and subscriptions. */
  destroy(): void;
}

/** The value at a TanStack Form name in `values`. */
export function valueAt(values: LeafFormValues, name: string): unknown {
  let current: unknown = values;
  for (const part of name.replace(/\[(\d+)\]/g, ".$1").split(".")) {
    if (typeof current !== "object" || current === null) return undefined;
    current = (current as Record<string, unknown>)[part];
  }
  return current;
}

interface ServerProblem {
  problem: Problem;
  /** The TanStack Form name of its field, or `null` when the path does not resolve. */
  name: string | null;
  /** The value at the path when the problem arrived. */
  value: unknown;
}

/** Creates a leaf form over a loaded document. */
export function createLeafForm(options: LeafFormOptions): LeafForm {
  const api: LeafFormApi =
    options.api ??
    new FormApi<
      LeafFormValues,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      unknown
    >({
      defaultValues: options.values,
    });
  const unmount = options.api === undefined ? api.mount() : () => {};
  const texts: FormTexts = { ...DEFAULT_TEXTS, ...options.texts };
  const now = options.now ?? (() => new Date());
  const refs = createRefStore(options.refs);
  const leaf = options.leaf ?? null;

  let base: LeafFormValues = options.values;
  let baseVersion = options.baseVersion;
  let server: ServerProblem[] = [];
  let clientProblems = validate(options.schema, options.contentType, api.state.values, refs);
  let state: FormState = {
    dirty: false,
    save: { phase: "idle" },
    reveal: "none",
    problems: clientProblems,
    blurred: new Set(),
    summary: null,
    summaryFocus: 0,
    baseVersion,
    offer: null,
    created: null,
    refsVersion: 0,
    revealSeq: 0,
    revealed: null,
    epoch: 0,
  };
  const listeners = new Set<() => void>();
  const flushers = new Set<() => void>();
  const flushAll = () => {
    for (const flush of flushers) flush();
  };
  let lastValues = api.state.values;
  let destroyed = false;
  // Read after an await through this function: `destroy()` can run meanwhile, which the narrowing
  // of TypeScript does not see.
  const isDestroyed = (): boolean => destroyed;
  let autosaveRun: string | null = null;
  const assetListeners = new Set<(asset: string) => void>();
  let slugEdited = false;
  const titleName = `fields.${contentTypeOf(options.schema, options.contentType)?.title ?? "title"}`;

  const notify = () => {
    for (const listener of listeners) listener();
  };

  /** Server problems first dropped when their value changed or a client problem says the same. */
  const merged = (): Problem[] => {
    const extra = server
      .map((entry) => entry.problem)
      .filter(
        (problem) =>
          !clientProblems.some(
            (client) =>
              client.key === problem.key &&
              formatFieldPath(client.path) === formatFieldPath(problem.path),
          ),
      );
    return [...clientProblems, ...extra];
  };

  /** Whether the summary of `action` still lists something. */
  const summaryLists = (
    problems: readonly Problem[],
    action: "save" | "publish",
    next: FormState,
  ): boolean =>
    problems.some(
      (problem) => summaryTiers(action).includes(problem.tier) && isVisible(next, problem),
    );

  const update = (patch: Partial<FormState>) => {
    let next: FormState = { ...state, ...patch };
    if (next.summary !== null && !summaryLists(next.problems, next.summary, next)) {
      next = { ...next, summary: null };
    }
    state = next;
    notify();
  };

  // --- the local backup ---
  let backup: BackupStore | null = null;
  let backupTimer: ReturnType<typeof setInterval> | null = null;
  let lastWritten: LeafFormValues | null = null;
  /** "Discard changes" in the leave guard: the form is left unsaved and writes no backup again. */
  let discarded = false;
  const backupReady: Promise<BackupStore | null> =
    leaf === null || options.user === undefined || options.user === null
      ? Promise.resolve(null)
      : Promise.resolve(options.backup ?? null).catch(() => null);

  /**
   * The key of the form's own record: set aside by a fifth part while the offered record holds the
   * plain key, so a write never replaces the offered record (5.7).
   */
  const ownKey = (): BackupKey | null => {
    const user = options.user;
    if (leaf === null || user === undefined || user === null || baseVersion === null) return null;
    const plain: BackupKey = [user, leaf, options.site, baseVersion];
    return state.offer !== null && equal(state.offer.key, plain)
      ? [user, leaf, options.site, baseVersion, 1]
      : plain;
  };

  /** Writes the form's own record; the offered record is kept. */
  const writeBackup = () => {
    const key = ownKey();
    if (backup === null || key === null || discarded) return;
    const values = api.state.values;
    if (lastWritten === values) return;
    lastWritten = values;
    backup
      .write(
        {
          key,
          base_version: key[3],
          base,
          values,
          saved_at: now().toISOString(),
          admin_version: "",
        },
        state.offer?.key ?? null,
      )
      .catch(() => {
        backup = null;
      });
  };

  /** Deletes the form's own record (and any other of this user, leaf and site but the offered one). */
  const deleteOwnBackup = () => {
    lastWritten = null;
    if (backup === null || leaf === null || options.user === undefined || options.user === null)
      return;
    backup.remove(options.user, leaf, options.site, state.offer?.key ?? null).catch(() => {
      backup = null;
    });
  };

  const syncBackupTimer = () => {
    if (state.dirty && backup !== null && backupTimer === null && !discarded) {
      backupTimer = setInterval(writeBackup, BACKUP_INTERVAL_MS);
    } else if (!state.dirty && backupTimer !== null) {
      clearInterval(backupTimer);
      backupTimer = null;
    }
  };

  const onPageHide = () => {
    if (state.dirty) writeBackup();
  };
  if (typeof window !== "undefined") window.addEventListener("pagehide", onPageHide);

  const initialized: Promise<void> = backupReady.then(async (store) => {
    if (
      destroyed ||
      store === null ||
      leaf === null ||
      options.user === undefined ||
      options.user === null
    )
      return;
    backup = store;
    try {
      const record = await store.find(options.user, leaf, options.site);
      if (isDestroyed() || record === null) return;
      // Compared with the loaded document: input typed before the lookup answered keeps the offer.
      if (equal(record.values, options.values)) {
        await store.remove(options.user, leaf, options.site);
      } else {
        update({ offer: record });
      }
    } catch {
      backup = null;
    } finally {
      if (!isDestroyed()) syncBackupTimer();
    }
  });

  // --- values ---
  const onValues = () => {
    const values = api.state.values;
    if (values === lastValues) return;
    lastValues = values;
    const dirty = !equal(values, base);
    clientProblems = validate(options.schema, options.contentType, values, refs);
    server = server.filter(
      (entry) => entry.name === null || equal(valueAt(values, entry.name), entry.value),
    );
    let save = state.save;
    if (dirty && save.phase !== "saving" && save.phase !== "dirty") save = { phase: "dirty" };
    if (!dirty && save.phase === "dirty") save = { phase: "idle" };
    const wasDirty = state.dirty;
    update({ dirty, save, problems: merged() });
    // Clean by editing deletes the form's own backup; an offered one only goes by its banner.
    if (wasDirty && !dirty) deleteOwnBackup();
    syncBackupTimer();
  };
  const subscription = api.store.subscribe(onValues);

  const setBase = (next: LeafFormValues, version: number | null) => {
    const changed = version !== baseVersion;
    base = next;
    baseVersion = version;
    const dirty = !equal(api.state.values, base);
    update({ dirty, baseVersion, epoch: changed ? state.epoch + 1 : state.epoch });
    syncBackupTimer();
  };

  /** Replaces the values without touching the fields' meta (blur state, focus). */
  const setValues = (values: LeafFormValues) => {
    api.setFieldValue("slug", values.slug, { dontUpdateMeta: true });
    api.setFieldValue("fields", values.fields, { dontUpdateMeta: true });
  };

  /**
   * The input of the write; keys the schema description does not know are left out while it is
   * current (5.1 rule 2). A stale one may lack keys the server knows, which a block or list item
   * would then lose, so they stay in.
   */
  const toSaveInput = () => {
    const values = api.state.values;
    const stale = options.schemaStale?.() === true;
    const fields = writtenFields(options.schema, options.contentType, values.fields, stale);
    if (leaf === null) {
      const input: Record<string, unknown> & { fields: Record<string, unknown>; slug?: string } = {
        site: options.site,
        parent: options.parent ?? null,
        content_type: options.contentType,
        fields,
      };
      if (values.slug !== "") input.slug = values.slug;
      return input;
    }
    const input: Record<string, unknown> & { fields: Record<string, unknown>; slug?: string } = {
      leaf,
      site: options.site,
      base_version: baseVersion,
      fields,
    };
    // A cleared slug is sent, so the server refuses it. One that was empty already (the home page)
    // is left out.
    if (values.slug !== "" || base.slug !== "") input.slug = values.slug;
    return input;
  };

  const attachServerProblems = (error: AdminError, tier: Tier) => {
    const values = api.state.values;
    server = fieldProblems(error).map((entry) => {
      const path = parseFieldPath(entry.path);
      const name = isSlugPath(path) ? "slug" : toFormName(path, values);
      const problem: Problem = {
        path,
        key: entry.key,
        args: { ...entry.args },
        tier,
        origin: "server",
      };
      return { problem, name, value: name === null ? undefined : valueAt(values, name) };
    });
  };

  /** The leaf a create made, until the form navigates to it. */
  let created: { leaf: string; version: number } | null = null;

  // A publish refused right after this leaf was created on `leaf.create`: its problems show here.
  if (leaf !== null && baseVersion !== null) {
    const refusal = takeRefusedPublish(options.site, leaf, baseVersion);
    if (refusal !== null) {
      attachServerProblems(refusal, "publish");
      update({ problems: merged(), reveal: "publish", summary: "publish", summaryFocus: 1 });
    }
  }

  const openCreated = async () => {
    if (created === null) return;
    await options.navigate?.(`/admin/sites/${options.site}/leaves/${created.leaf}`, {
      replace: true,
    });
  };

  /**
   * Whether the form took in the newer version that refused a write sent at `sentVersion`: now, or
   * already, by a poll that ran beside the write.
   */
  const tookNewer = async (sentVersion: number | null): Promise<boolean> =>
    baseVersion !== sentVersion || (await options.absorbNewer?.()) === true;

  /**
   * Dispatches the save of the current values; resolves `true` on success. `run` makes it an
   * autosave of that run: no toast, and the run identifier goes with the input. `absorbed` tells
   * that the save runs again over a newer version that `absorbNewer` took in.
   */
  const dispatchSave = async (
    retried = false,
    run: string | null = null,
    absorbed = false,
  ): Promise<boolean> => {
    const data = options.data;
    if (data === null || data === undefined) return false;
    const forgotten = forgottenVideos(options, base, api.state.values, now());
    if (forgotten.length > 0) {
      update({ save: { phase: "saving", automatic: run !== null } });
      // Without an answer the video is saved as one whose details nobody asked for.
      await Promise.allSettled(forgotten.map((url) => data.read("embed_resolve", { url })));
      flushAll();
    }
    const sent = api.state.values;
    const sentVersion = baseVersion;
    const input: Record<string, unknown> = toSaveInput();
    if (run !== null) input["autosave_run"] = run;
    update({ save: { phase: "saving", automatic: run !== null }, epoch: state.epoch + 1 });
    let output: { version?: number; leaf?: string };
    try {
      output =
        leaf === null
          ? ((await data.dispatch("leaf_create", input as never)) as {
              version?: number;
              leaf?: string;
            })
          : ((await data.dispatch("leaf_update", input as never)) as { version?: number });
    } catch (error) {
      const failure =
        error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
      if (failure.kind === "stale_version" && !absorbed && (await tookNewer(sentVersion))) {
        return dispatchSave(retried, run, true);
      }
      return saveFailed(failure, retried, run);
    }
    server = [];
    base = sent;
    baseVersion = typeof output.version === "number" ? output.version : baseVersion;
    const dirty = !equal(api.state.values, base);
    update({
      dirty,
      baseVersion,
      problems: merged(),
      save: { phase: "saved", at: now().toISOString() },
      epoch: state.epoch + 1,
    });
    if (dirty) update({ save: { phase: "dirty" } });
    else deleteOwnBackup();
    syncBackupTimer();
    if (leaf === null) {
      if (options.texts?.created !== undefined) options.toasts?.success(options.texts.created());
      created =
        typeof output.leaf === "string" ? { leaf: output.leaf, version: baseVersion ?? 0 } : null;
      if (created !== null) {
        update({ created: created.leaf });
        options.onCreated?.(created.leaf);
      }
    } else {
      const skipped = skippedOf(output);
      if (run === null) {
        if (skipped.length > 0 && texts.savedSkipped !== undefined) {
          options.toasts?.persistent(texts.savedSkipped(skipped));
        } else {
          options.toasts?.success(texts.saved());
        }
      }
      await options.reload?.();
    }
    return true;
  };

  const saveFailed = async (
    failure: AdminError,
    retried: boolean,
    run: string | null,
  ): Promise<boolean> => {
    switch (failure.kind) {
      case "validation_failed":
        attachServerProblems(failure, "save");
        // An autosave shows the problems inline and leaves focus where the user types.
        update(
          run === null
            ? {
                save: { phase: "failed" },
                problems: merged(),
                summary: "save",
                summaryFocus: state.summaryFocus + 1,
              }
            : { save: { phase: "failed" }, problems: merged() },
        );
        return false;
      case "stale_version":
        update({ save: { phase: "failed" } });
        if (run === null) options.onStale?.(failure);
        else options.onStaleAutosave?.(failure);
        return false;
      case "trashed":
        update({ save: { phase: "failed" } });
        options.onTrashed?.(failure);
        return false;
      case "unauthenticated": {
        update({ save: { phase: "failed" } });
        if (retried || options.reauthenticate === undefined) return false;
        const choice = await options.reauthenticate();
        return choice === "retry" ? dispatchSave(true, run) : false;
      }
      case "permission_denied":
        options.toasts?.error(texts.denied());
        update({ save: { phase: "failed" } });
        await options.refreshSession?.();
        return false;
      default:
        options.toasts?.persistent(texts.saveFailed(), () => {
          void form.saveNow();
        });
        update({ save: { phase: "failed" } });
        return false;
    }
  };

  const reveal = (level: RevealLevel): RevealLevel =>
    level === "publish" || state.reveal === "publish"
      ? "publish"
      : level === "save" || state.reveal === "save"
        ? "save"
        : "none";

  const form: LeafForm = {
    api,
    schema: options.schema,
    contentType: options.contentType,
    site: options.site,
    leaf,
    refs,
    get values() {
      return api.state.values;
    },
    get base() {
      return base;
    },
    get baseVersion() {
      return baseVersion;
    },
    get dirty() {
      return state.dirty;
    },
    get problems() {
      return state.problems;
    },
    get save() {
      return state.save;
    },
    get reveal() {
      return state.reveal;
    },
    getState: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    setValue(name, value) {
      api.setFieldValue(name as never, value as never);
      if (options.followSlug === true && !slugEdited && name === titleName) {
        api.setFieldValue("slug", slugify(typeof value === "string" ? value : ""));
      }
    },
    pushItem(name, item) {
      api.pushFieldValue(name as never, item as never);
    },
    setSlug(slug) {
      slugEdited = true;
      api.setFieldValue("slug", slug);
    },
    getValue(name) {
      return valueAt(api.state.values, name);
    },
    blur(path) {
      const key = formatFieldPath(path);
      if (state.blurred.has(key)) return;
      update({ blurred: new Set([...state.blurred, key]) });
    },
    check() {
      flushAll();
      if (clientProblems.length === 0) return true;
      update({ reveal: "publish", summary: "publish", summaryFocus: state.summaryFocus + 1 });
      return false;
    },
    refuse(error) {
      attachServerProblems(error, "save");
      update({
        problems: merged(),
        reveal: reveal("save"),
        summary: "save",
        summaryFocus: state.summaryFocus + 1,
      });
    },
    async saveNow() {
      if (state.save.phase === "saving" || state.created !== null) return false;
      autosaveRun = null;
      flushAll();
      if (clientProblems.some((problem) => problem.tier === "save")) {
        update({ reveal: reveal("save"), summary: "save", summaryFocus: state.summaryFocus + 1 });
        return false;
      }
      if (!state.dirty && leaf !== null) {
        options.toasts?.success(texts.noChanges());
        return false;
      }
      const saved = await dispatchSave();
      if (saved) await openCreated();
      return saved;
    },
    async publish() {
      if (state.save.phase === "saving" || state.created !== null) return false;
      autosaveRun = null;
      flushAll();
      if (clientProblems.length > 0) {
        update({ reveal: "publish", summary: "publish", summaryFocus: state.summaryFocus + 1 });
        return false;
      }
      if ((state.dirty || leaf === null) && !(await dispatchSave())) return false;
      const data = options.data;
      const target = leaf ?? created?.leaf ?? null;
      if (data === null || data === undefined || baseVersion === null || target === null)
        return false;
      const publishNow = async () =>
        (await data.dispatch("leaf_publish", {
          leaf: target,
          site: options.site,
          base_version: baseVersion ?? 0,
        })) as unknown as Readonly<Record<string, unknown>>;
      const sentVersion = baseVersion;
      let output: Readonly<Record<string, unknown>>;
      try {
        output = await publishNow().catch(async (error: unknown) => {
          const stale = error instanceof AdminError && error.kind === "stale_version";
          if (stale && (await tookNewer(sentVersion))) return publishNow();
          throw error;
        });
      } catch (error) {
        const failure =
          error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
        if (failure.kind === "validation_failed") {
          attachServerProblems(failure, "publish");
          update({ problems: merged(), summary: "publish", summaryFocus: state.summaryFocus + 1 });
          // The create screen is left for the created leaf: its form shows the problems.
          if (created !== null)
            handOverRefusedPublish(options.site, created.leaf, created.version, failure);
        } else if (failure.kind === "stale_version") options.onStale?.(failure);
        else if (failure.kind === "trashed") options.onTrashed?.(failure);
        else if (failure.kind === "permission_denied") options.toasts?.error(texts.denied());
        else options.toasts?.persistent(texts.saveFailed());
        await openCreated();
        return false;
      }
      if (options.texts?.published !== undefined)
        options.toasts?.success(options.texts.published(output));
      if (leaf === null) await openCreated();
      else await options.reload?.();
      return true;
    },
    async autosave() {
      if (state.save.phase === "saving") return "busy";
      flushAll();
      if (clientProblems.some((problem) => problem.tier === "save")) {
        update({ reveal: reveal("save") });
        return "blocked";
      }
      if (!state.dirty || leaf === null) return "clean";
      autosaveRun ??= newUid();
      return (await dispatchSave(false, autosaveRun)) ? "saved" : "failed";
    },
    endAutosaveRun() {
      autosaveRun = null;
    },
    assetUpdated(asset) {
      for (const listener of assetListeners) listener(asset);
    },
    onAssetUpdated(listener) {
      assetListeners.add(listener);
      return () => {
        assetListeners.delete(listener);
      };
    },
    async saveThen(action) {
      if (state.save.phase === "saving" || state.created !== null) return false;
      autosaveRun = null;
      flushAll();
      if (clientProblems.length > 0) {
        update({ reveal: "publish", summary: "publish", summaryFocus: state.summaryFocus + 1 });
        return false;
      }
      if ((state.dirty || leaf === null) && !(await dispatchSave())) return false;
      if (baseVersion === null) return false;
      await action(baseVersion);
      return true;
    },
    loadDocument(values, version) {
      autosaveRun = null;
      server = [];
      base = values;
      const changed = version !== baseVersion;
      baseVersion = version;
      setValues(values);
      update({
        dirty: !equal(api.state.values, base),
        baseVersion,
        save: { phase: "idle" },
        reveal: "none",
        summary: null,
        problems: merged(),
        epoch: changed ? state.epoch + 1 : state.epoch,
      });
      syncBackupTimer();
      void form.resolveRefs();
    },
    awaitsPoster() {
      return awaitsPoster(options, base);
    },
    takePosters(theirs, version) {
      flushAll();
      const mine = api.state.values;
      const next = withPosters(options, base, mine, theirs);
      if (next === null) return false;
      setBase(theirs, version);
      setValues(next);
      void form.resolveRefs();
      return true;
    },
    mergeWith(values, theirs, version) {
      autosaveRun = null;
      setBase(theirs, version);
      setValues(values);
      void form.resolveRefs();
    },
    async overwriteWith(theirs, version) {
      if (state.save.phase === "saving") return false;
      autosaveRun = null;
      setBase(theirs, version);
      return dispatchSave();
    },
    discardMine(theirs, version) {
      form.loadDocument(theirs, version);
      deleteOwnBackup();
    },
    toSaveInput,
    restoreBackup() {
      const record = state.offer;
      if (record === null) return;
      api.setFieldValue("slug", record.values.slug, { dontUpdateMeta: true });
      api.setFieldValue("fields", record.values.fields, { dontUpdateMeta: true });
      update({ offer: null });
      setBase(record.base, record.base_version);
      // The restored record is the form's own backup from now on: written under the form's key,
      // which replaces it and deletes the others.
      if (state.dirty) writeBackup();
      else deleteOwnBackup();
      void form.resolveRefs();
    },
    discardBackup() {
      const record = state.offer;
      if (record === null) return;
      update({ offer: null });
      backup?.delete(record.key).catch(() => {
        backup = null;
      });
    },
    discardChanges() {
      discarded = true;
      if (backupTimer !== null) clearInterval(backupTimer);
      backupTimer = null;
      deleteOwnBackup();
    },
    async resolveRefs() {
      const data = options.data;
      if (data === null || data === undefined) return;
      const found = extractReferences(api.state.values.fields, options.schema, options.contentType);
      const leaves = found.leaves.filter((id) => !refs.leaves.has(id));
      const assets = found.assets.filter((id) => !refs.assets.has(id));
      if (leaves.length === 0 && assets.length === 0) return;
      try {
        const answer = await data.read("ref_summaries", { site: options.site, leaves, assets });
        form.addRefs(answer);
      } catch {
        // The rows show the identifiers until the next load.
      }
    },
    addRefs(seed) {
      addToRefStore(refs, seed);
      clientProblems = validate(options.schema, options.contentType, api.state.values, refs);
      update({ problems: merged(), refsVersion: state.refsVersion + 1 });
    },
    revealPath(path) {
      update({ revealSeq: state.revealSeq + 1, revealed: path });
    },
    beforeSave(flush) {
      flushers.add(flush);
      return () => {
        flushers.delete(flush);
      };
    },
    ready: () => initialized,
    destroy() {
      destroyed = true;
      subscription.unsubscribe();
      unmount();
      if (backupTimer !== null) clearInterval(backupTimer);
      backupTimer = null;
      if (typeof window !== "undefined") window.removeEventListener("pagehide", onPageHide);
      listeners.clear();
      assetListeners.clear();
    },
  };
  return form;
}

/** Publishes refused right after a create, by site and leaf, until the created leaf's form opens. */
const refusedPublishes = new Map<string, { version: number; error: AdminError }>();

function handOverRefusedPublish(site: string, leaf: string, version: number, error: AdminError) {
  refusedPublishes.set(`${site}/${leaf}`, { version, error });
}

/** The refusal handed over for a leaf at `version`, once. */
function takeRefusedPublish(site: string, leaf: string, version: number): AdminError | null {
  const entry = refusedPublishes.get(`${site}/${leaf}`);
  refusedPublishes.delete(`${site}/${leaf}`);
  return entry !== undefined && entry.version === version ? entry.error : null;
}

/** The tiers a summary lists: the save tier after a save attempt, both after a publish attempt. */
export function summaryTiers(action: "save" | "publish"): readonly Tier[] {
  return action === "save" ? ["save"] : ["save", "publish"];
}

/**
 * Whether a problem shows inline, counts on its tab and block header and marks its field invalid:
 * a server problem always; a client problem once its field lost focus, or when the reveal level
 * covers its tier.
 */
export function isVisible(state: FormState, problem: Problem): boolean {
  if (problem.origin === "server") return true;
  if (state.reveal === "publish") return true;
  if (state.reveal === "save" && problem.tier === "save") return true;
  return state.blurred.has(formatFieldPath(problem.path));
}

/** The entries of the error summary: the visible problems of the attempted action. */
export function summaryProblems(state: FormState): Problem[] {
  if (state.summary === null) return [];
  const tiers = summaryTiers(state.summary);
  return state.problems.filter(
    (problem) => tiers.includes(problem.tier) && isVisible(state, problem),
  );
}

/** A selected part of the form's state; the component renders again only when it changes. */
export function useFormState<T>(form: LeafForm, select: (state: FormState) => T): T {
  return useSyncExternalStore(form.subscribe, () => select(form.getState()));
}

/**
 * The leaf form of a component: TanStack Form's instance from `useForm` over the loaded values,
 * handed once to `create`; destroyed when the component unmounts.
 */
export function useLeafForm(
  values: LeafFormValues,
  create: (api: LeafFormApi) => LeafForm,
): LeafForm {
  const api = useForm<
    LeafFormValues,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    unknown
  >({ defaultValues: values });
  const [form] = useState(() => create(api));
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      // A remount in the same commit (React's strict mode) keeps the form.
      queueMicrotask(() => {
        if (!alive.current) form.destroy();
      });
    };
  }, [form]);
  return form;
}

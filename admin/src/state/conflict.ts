// The conflict flow of a form: a newer version arrives (by a poll, a reload or a stale answer), the
// conflict dialog compares three documents (what the edits were based on, the form, theirs), and
// the trashed dialog keeps the edits downloadable when the item went to the trash meanwhile. One
// machine, generic over the read of their document and the form it works on, runs every form that
// has these dialogs (7.3): the leaf form and the asset form.

import type { AdminData } from "../data/client";
import type { ReadLeafGetOutput } from "../data/contract.gen";
import { AdminError, staleInfo, trashInfo } from "../data/errors";
import type { Fields } from "../form/types";
import type { LeafForm, LeafFormOptions } from "../form/model";
import { t } from "../i18n";
import { equal } from "../lib/equal";

/** The values a conflict compares: the fields of a document and, for a leaf, its slug. */
export interface ConflictValues {
  slug?: string;
  fields: Fields;
}

/** The top-level field handles each side changed, plus `_slug` for the slug. */
export interface ConflictView {
  both: string[];
  onlyTheirs: string[];
  onlyMine: string[];
}

/** The key of the slug in a conflict view. */
export const SLUG_KEY = "_slug";

function valueOf(values: ConflictValues, key: string): unknown {
  return key === SLUG_KEY ? values.slug : values.fields[key];
}

/**
 * Which top-level fields (and the slug) changed on each side since `base`. A blocks field, a list
 * or an embedded struct counts as one field. The lists follow `order` (the schema's field order)
 * and then the remaining keys as they first appear; the slug comes last.
 */
export function classify(
  base: ConflictValues,
  mine: ConflictValues,
  theirs: ConflictValues,
  order: readonly string[] = [],
): ConflictView {
  const keys: string[] = [];
  const add = (key: string) => {
    if (key !== SLUG_KEY && !keys.includes(key)) keys.push(key);
  };
  for (const key of order) add(key);
  for (const values of [base, mine, theirs]) for (const key of Object.keys(values.fields)) add(key);
  if (base.slug !== undefined || mine.slug !== undefined || theirs.slug !== undefined) {
    keys.push(SLUG_KEY);
  }
  const view: ConflictView = { both: [], onlyTheirs: [], onlyMine: [] };
  for (const key of keys) {
    const before = valueOf(base, key);
    const byMe = !equal(valueOf(mine, key), before);
    const byThem = !equal(valueOf(theirs, key), before);
    if (byMe && byThem) view.both.push(key);
    else if (byThem) view.onlyTheirs.push(key);
    else if (byMe) view.onlyMine.push(key);
  }
  return view;
}

/** Their document with every field of `both` and `onlyMine` taken from mine: mine win. */
export function merge<V extends ConflictValues>(mine: V, theirs: V, view: ConflictView): V {
  const fields: Fields = { ...theirs.fields };
  const removed = new Set<string>();
  let slug = theirs.slug;
  for (const key of [...view.both, ...view.onlyMine]) {
    if (key === SLUG_KEY) slug = mine.slug;
    else if (key in mine.fields) fields[key] = mine.fields[key];
    else removed.add(key);
  }
  const out = {
    ...theirs,
    fields: Object.fromEntries(Object.entries(fields).filter(([key]) => !removed.has(key))),
  };
  if (slug !== undefined) out.slug = slug;
  return out;
}

/** How an actor is named: "Paula Publisher", or "Content agent (Paula Publisher)" for a token. */
export function actorLabel(
  actor: unknown,
  texts: { token: (token: string, owner: string) => string; system: () => string },
): string {
  if (typeof actor !== "object" || actor === null) return "";
  const { kind, name, token_name: tokenName, namespace } = actor as Record<string, unknown>;
  const owner = typeof name === "string" ? name : "";
  if (kind === "token") return texts.token(typeof tokenName === "string" ? tokenName : "", owner);
  if (kind === "system") return texts.system();
  if (kind === "extension") return typeof namespace === "string" ? namespace : texts.system();
  return owner;
}

/** An actor as the admin names it, in the active language. */
export function actorName(actor: unknown): string {
  return actorLabel(actor, {
    token: (token, owner) => t("actor.token", { token, owner }),
    system: () => t("actor.system"),
  });
}

/** The JSON file "Download my changes" offers: the form's state, built in the browser. */
export function changesFile(input: {
  leaf: string;
  site: string;
  contentType: string;
  baseVersion: number | null;
  values: ConflictValues;
  savedAt: string;
}): { name: string; json: string } {
  const slug = input.values.slug ?? "";
  const body = {
    leaf: input.leaf,
    site: input.site,
    content_type: input.contentType,
    base_version: input.baseVersion,
    saved_at: input.savedAt,
    slug,
    fields: input.values.fields,
  };
  return {
    name: `${slug === "" ? input.leaf : slug}-${input.site}-changes.json`,
    json: `${JSON.stringify(body, null, 2)}\n`,
  };
}

/** Who saved the newer version, and when. */
export interface Newer {
  actor: unknown;
  at: string | null;
}

/** Their document, as the read returned it: the values a conflict compares and who saved them. */
export interface Theirs<V extends ConflictValues = ConflictValues> {
  values: V;
  version: number;
  actor: unknown;
  at: string | null;
}

/** The leaf's document, as `leaf_get` returned it. */
export type LeafTheirs = Theirs<ConflictValues & { slug: string }>;

export type ConflictDialog<T extends Theirs = Theirs> =
  | { phase: "loading"; newer: Newer }
  | { phase: "failed"; newer: Newer }
  | { phase: "ready"; newer: Newer; theirs: T; view: ConflictView };

export interface ConflictState<T extends Theirs = Theirs> {
  /** The banner of a dirty form: someone saved a newer version. */
  banner: Newer | null;
  dialog: ConflictDialog<T> | null;
  /** The trashed dialog: who moved the item to the trash and when (`null` when not known). */
  trashed: Newer | null;
}

export type LeafConflictState = ConflictState<LeafTheirs>;

/** The form a conflict flow works on, in the flow's terms. */
export interface ConflictForm<T extends Theirs> {
  /** What the edits were based on. */
  readonly base: T["values"];
  /** The form's values. */
  readonly values: T["values"];
  readonly baseVersion: number | null;
  readonly dirty: boolean;
  /** A save is in flight. */
  saving(): boolean;
  /** A newer version was loaded: `values = base = theirs`, the save state idle. */
  load(theirs: T): void;
  /** "Merge changes": the merged values over their document, which becomes the base. */
  merge(merged: T["values"], theirs: T): void;
  /** "Overwrite with mine": their document becomes the base, then the values are saved. */
  overwrite(theirs: T): Promise<boolean>;
  /** "Discard mine": their document is loaded (and a local backup deleted). */
  discard(theirs: T): void;
  /** Whether a newer version may be one that `absorb` takes in. */
  mayAbsorb?(): boolean;
  /** Takes in a version nobody has to decide about; `false` for any other, changing nothing. */
  absorb?(theirs: T): boolean;
}

export interface ConflictOptions<T extends Theirs> {
  /** The form; or `attach` it once it exists. */
  form?: ConflictForm<T>;
  /** Reads their document (`leaf_get`, `asset_get`). */
  read: () => Promise<T>;
  /** The order of the keys in the dialog's lists (the schema's field order). */
  order?: () => readonly string[];
  /** Where "Updated with changes by {actor}." and "Merged. Review and save." go. */
  toasts?: { success(text: string): void } | undefined;
  /** The screen's props should be read again (the badge, the status card). */
  onLoaded?: (() => void) | undefined;
}

/** The conflict flow of one form. */
export interface Conflict<T extends Theirs = Theirs> {
  getState: () => ConflictState<T>;
  subscribe: (listener: () => void) => () => void;
  /** A poll, a reload or a stale publish of a clean form reported another version. */
  newerVersion(newer: Newer): Promise<void>;
  /**
   * Runs the user's own write of the working draft outside the form (a copy from another site),
   * whose result gives the new version (`null`: nothing was written). While it runs, another
   * version is not taken in; afterwards the form takes the newest version, without the toast of
   * someone else's save when that is the write's own version.
   */
  ownWrite<R>(write: () => Promise<R>, versionOf: (result: R) => number | null): Promise<R>;
  /**
   * Takes in the newest version when nobody has to decide about it, without a word to the user;
   * resolves whether it did.
   */
  absorb(): Promise<boolean>;
  /** A save or publish answered `stale_version`. */
  stale(error: AdminError): Promise<void>;
  /** A write answered `trashed`, or a poll reported the item in the trash. */
  trashed(newer: Newer): void;
  /** "Review now", or a stale save of a dirty form: fetches theirs and opens the dialog. */
  openDialog(newer?: Newer): Promise<void>;
  merge(): void;
  overwrite(): Promise<void>;
  discard(): void;
  /** "Cancel" or Escape: nothing changes. */
  cancel(): void;
}

/** A conflict flow whose form can be attached after the flow was created. */
export interface FormConflict<T extends Theirs> extends Conflict<T> {
  attach(form: ConflictForm<T>): void;
}

/**
 * Who moved the item to the trash and when, from an error that says it is gone: `trashed`
 * carries both when the server knows them, `not_found` (a read of an item in the trash) neither.
 * `null` for any other error.
 */
export function trashedBy(error: unknown): Newer | null {
  if (!(error instanceof AdminError)) return null;
  if (error.kind === "not_found") return { actor: null, at: null };
  const info = trashInfo(error);
  return info === null ? null : { actor: info.actor, at: info.at };
}

/** The conflict flow of a form, over the read of their document. */
export function createConflict<T extends Theirs>(options: ConflictOptions<T>): FormConflict<T> {
  let attached: ConflictForm<T> | null = options.form ?? null;
  const formOf = (): ConflictForm<T> => {
    if (attached === null) throw new Error("No form is attached to the conflict flow.");
    return attached;
  };
  let state: ConflictState<T> = { banner: null, dialog: null, trashed: null };
  const listeners = new Set<() => void>();
  const update = (patch: Partial<ConflictState<T>>) => {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  };
  const busy = () => formOf().saving();
  // The user's own writes outside the form: how many run, the last version one wrote, and whether
  // another version was reported meanwhile.
  let ownWrites = 0;
  let ownVersion: number | null = null;
  let missed = false;

  const controller: FormConflict<T> = {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    async newerVersion(newer) {
      const form = formOf();
      // A function, as typing can make the form dirty while the read below is pending, which the
      // narrowing of TypeScript does not see.
      const editing = () => form.dirty || busy();
      if (state.trashed !== null) return;
      if (ownWrites > 0) {
        missed = true;
        return;
      }
      if (!busy() && (await controller.absorb())) return;
      if (editing()) {
        if (state.dialog === null && state.banner?.at !== newer.at) update({ banner: newer });
        return;
      }
      let theirs: T;
      try {
        theirs = await options.read();
      } catch (error) {
        // Who moved it comes from the error, never from the newer version's save.
        const gone = trashedBy(error);
        if (gone !== null) controller.trashed(gone);
        return;
      }
      // Typing during the read made the form dirty: the edits stay, the banner tells.
      if (editing()) {
        if (theirs.version !== form.baseVersion && state.dialog === null) update({ banner: newer });
        return;
      }
      if (theirs.version === form.baseVersion) return;
      form.load(theirs);
      update({ banner: null });
      // The user's own write: nobody else changed it, and the screen's props were read with it.
      if (theirs.version === ownVersion) return;
      options.toasts?.success(
        t("conflict.updated", { actor: actorName(newer.actor ?? theirs.actor) }),
      );
      options.onLoaded?.();
    },
    async ownWrite(write, versionOf) {
      ownWrites += 1;
      let wrote = false;
      try {
        const result = await write();
        const version = versionOf(result);
        if (version !== null) {
          ownVersion = version;
          wrote = true;
        }
        return result;
      } finally {
        ownWrites -= 1;
        if (ownWrites === 0 && (wrote || missed)) {
          missed = false;
          void controller.newerVersion({ actor: null, at: null });
        }
      }
    },
    async absorb() {
      const form = formOf();
      if (form.mayAbsorb?.() !== true) return false;
      let theirs: T;
      try {
        theirs = await options.read();
      } catch {
        // The flow that asked reads again and says what is wrong.
        return false;
      }
      // A save beside the read can have made this version an old one.
      if (theirs.version <= (form.baseVersion ?? 0) || form.absorb?.(theirs) !== true) return false;
      update({ banner: null });
      options.onLoaded?.();
      return true;
    },
    async stale(error) {
      const info = staleInfo(error);
      const newer: Newer = { actor: info?.actor ?? null, at: info?.at ?? null };
      if (!formOf().dirty && !busy()) {
        await controller.newerVersion(newer);
        return;
      }
      await controller.openDialog(newer);
    },
    trashed(newer) {
      update({ trashed: newer, dialog: null, banner: null });
    },
    async openDialog(given) {
      const newer = given ?? state.banner ?? { actor: null, at: null };
      const loading: ConflictDialog<T> = { phase: "loading", newer };
      update({ dialog: loading });
      // Cancel (Escape) closed the dialog during the read, or a later request took its place: this
      // read's answer no longer opens or changes a dialog.
      const closed = () => state.dialog !== loading;
      let theirs: T;
      try {
        theirs = await options.read();
      } catch (error) {
        const gone = trashedBy(error);
        if (gone !== null) controller.trashed(gone);
        else if (!closed()) update({ dialog: { phase: "failed", newer } });
        return;
      }
      if (closed()) return;
      const form = formOf();
      const view = classify(form.base, form.values, theirs.values, options.order?.());
      update({
        dialog: {
          phase: "ready",
          newer: { actor: newer.actor ?? theirs.actor, at: newer.at ?? theirs.at },
          theirs,
          view,
        },
      });
    },
    merge() {
      const dialog = state.dialog;
      if (dialog?.phase !== "ready") return;
      const form = formOf();
      form.merge(merge(form.values, dialog.theirs.values, dialog.view), dialog.theirs);
      update({ dialog: null, banner: null });
      options.toasts?.success(t("conflict.merged"));
    },
    async overwrite() {
      const dialog = state.dialog;
      if (dialog?.phase !== "ready") return;
      update({ dialog: null, banner: null });
      await formOf().overwrite(dialog.theirs);
    },
    discard() {
      const dialog = state.dialog;
      if (dialog?.phase !== "ready") return;
      formOf().discard(dialog.theirs);
      update({ dialog: null, banner: null });
      options.onLoaded?.();
    },
    cancel() {
      update({ dialog: null });
    },
    attach(form) {
      attached = form;
    },
  };
  return controller;
}

export interface LeafConflictOptions {
  /** The form; or `attach` it once it exists. */
  form?: LeafForm;
  data: AdminData;
  /** The schema's field order of the content type, for the lists of the dialog. */
  order?: readonly string[];
  /** Where "Updated with changes by {actor}." and "Merged. Review and save." go. */
  toasts?: { success(text: string): void };
  /** The screen's props should be read again (the badge, the status card). */
  onLoaded?: () => void;
}

export interface LeafConflict extends Conflict<LeafTheirs> {
  /** The form whose conflicts this flow handles, when it was created after the flow. */
  attach(form: LeafForm): void;
}

function documentOf(doc: ReadLeafGetOutput.Root): LeafTheirs {
  return {
    values: { slug: doc.slug ?? "", fields: doc.fields ?? {} },
    version: doc.version ?? 0,
    actor: doc.draft?.updated_by ?? null,
    at: doc.draft?.updated_at ?? null,
  };
}

/** A leaf form in the terms of the conflict flow. */
function leafConflictForm(form: LeafForm): ConflictForm<LeafTheirs> {
  return {
    get base() {
      return form.base;
    },
    get values() {
      return form.values;
    },
    get baseVersion() {
      return form.baseVersion;
    },
    get dirty() {
      return form.dirty;
    },
    saving: () => form.getState().save.phase === "saving",
    load(theirs) {
      form.loadDocument(theirs.values, theirs.version);
    },
    merge(merged, theirs) {
      form.mergeWith(merged, theirs.values, theirs.version);
    },
    overwrite: (theirs) => form.overwriteWith(theirs.values, theirs.version),
    discard(theirs) {
      form.discardMine(theirs.values, theirs.version);
    },
    mayAbsorb: () => form.awaitsPoster(),
    absorb: (theirs) => form.takePosters(theirs.values, theirs.version),
  };
}

/** The conflict flow of a leaf form, over `leaf_get`. */
export function createLeafConflict(options: LeafConflictOptions): LeafConflict {
  let leafForm: LeafForm | null = null;
  const flow = createConflict<LeafTheirs>({
    read: async () => {
      if (leafForm === null) throw new Error("No form is attached to the conflict flow.");
      const { leaf, site } = leafForm;
      return documentOf(await options.data.read("leaf_get", { leaf: leaf ?? "", site }));
    },
    order: () => options.order ?? [],
    toasts: options.toasts,
    onLoaded: options.onLoaded,
  });
  const attach = (form: LeafForm) => {
    leafForm = form;
    flow.attach(leafConflictForm(form));
  };
  if (options.form !== undefined) attach(options.form);
  return { ...flow, attach };
}

/**
 * The options of a leaf form that hand `stale_version` and `trashed` to its conflict flow. A stale
 * autosave shows the banner of a newer version instead of the dialog.
 */
export function conflictHandlers(
  conflict: LeafConflict,
): Required<Pick<LeafFormOptions, "absorbNewer" | "onStale" | "onStaleAutosave" | "onTrashed">> {
  return {
    absorbNewer: () => conflict.absorb(),
    onStale: (error) => {
      void conflict.stale(error);
    },
    onStaleAutosave: (error) => {
      const info = staleInfo(error);
      void conflict.newerVersion({ actor: info?.actor ?? null, at: info?.at ?? null });
    },
    onTrashed: (error) => {
      conflict.trashed(trashedBy(error) ?? { actor: null, at: null });
    },
  };
}

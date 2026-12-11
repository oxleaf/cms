// The asset form: an asset's file name, folder, credit, focal point and alt text per site.
// TanStack Form holds the values; this module the rest (the asset the edits are based on, dirty
// tracking and the save with its problems). A stale save or one into the trash runs on the
// conflict flow of state/conflict.ts, the leaf form's (7.3 "Other forms").

import { FormApi } from "@tanstack/react-form";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { AdminData } from "../../data/client";
import type { ActionAssetUpdateInput, ReadAssetGetOutput } from "../../data/contract.gen";
import { AdminError, fieldProblems, type FieldProblem } from "../../data/errors";
import { equal } from "../../lib/equal";
import {
  createConflict,
  trashedBy,
  type Conflict,
  type ConflictForm,
  type Theirs,
} from "../../state/conflict";
import type { Fields } from "../types";

/** An asset as `asset_get` returns it (the actions return the same shape without transforms). */
export type AssetDoc = Omit<ReadAssetGetOutput.Root, "transforms"> & {
  transforms?: ReadAssetGetOutput.Root["transforms"];
};

export interface FocalPoint {
  x: number;
  y: number;
}

/** The values of the form. `filename` is the name without its extension, which cannot change. */
export interface AssetFormValues {
  filename: string;
  folder: string;
  credit: string;
  focal_point: FocalPoint | null;
  /** The alt text per site the user may view. */
  alt: Record<string, string>;
}

/** The parts of a file name: "hero-mountains" and "jpg". */
export function splitFilename(filename: string): { stem: string; extension: string } {
  const dot = filename.lastIndexOf(".");
  return dot < 0
    ? { stem: filename, extension: "" }
    : { stem: filename.slice(0, dot), extension: filename.slice(dot + 1) };
}

/** The form values of an asset. */
export function valuesOf(asset: AssetDoc): AssetFormValues {
  const alt: Record<string, string> = {};
  for (const [site, meta] of Object.entries(asset.meta)) alt[site] = meta?.alt ?? "";
  return {
    filename: splitFilename(asset.filename).stem,
    folder: asset.folder,
    credit: asset.credit,
    focal_point: asset.focal_point === null ? null : { ...asset.focal_point },
    alt,
  };
}

/** The key of a site's alt text in a conflict view. */
export const ALT_PREFIX = "alt.";

/**
 * The values as the conflict flow compares them: every input is one top-level key, the alt text
 * of each site its own (`alt.<site>`).
 */
export function flatten(values: AssetFormValues): Fields {
  const fields: Fields = {
    filename: values.filename,
    folder: values.folder,
    credit: values.credit,
    focal_point: values.focal_point,
  };
  for (const [site, alt] of Object.entries(values.alt)) fields[`${ALT_PREFIX}${site}`] = alt;
  return fields;
}

function unflatten(fields: Fields, shape: AssetFormValues): AssetFormValues {
  const alt: Record<string, string> = {};
  for (const site of Object.keys(shape.alt)) {
    const value = fields[`${ALT_PREFIX}${site}`];
    alt[site] = typeof value === "string" ? value : "";
  }
  const focal = fields["focal_point"];
  return {
    filename: typeof fields["filename"] === "string" ? fields["filename"] : shape.filename,
    folder: typeof fields["folder"] === "string" ? fields["folder"] : shape.folder,
    credit: typeof fields["credit"] === "string" ? fields["credit"] : shape.credit,
    focal_point: typeof focal === "object" && focal !== null ? { ...(focal as FocalPoint) } : null,
    alt,
  };
}

/** The keys of a conflict view in the order of the form. */
function orderOf(values: AssetFormValues): string[] {
  return [
    "filename",
    "folder",
    "credit",
    "focal_point",
    ...Object.keys(values.alt).map((site) => `${ALT_PREFIX}${site}`),
  ];
}

/** Their asset, as `asset_get` returned it, in the terms of the conflict flow. */
export type AssetTheirs = Theirs<{ fields: Fields }> & { doc: AssetDoc };

function theirsOf(doc: AssetDoc): AssetTheirs {
  return {
    values: { fields: flatten(valuesOf(doc)) },
    version: doc.version,
    actor: doc.updated_by,
    at: doc.updated_at,
    doc,
  };
}

/** The JSON file "Download my changes" offers for an asset: the form's state, built in the browser. */
export function assetChangesFile(input: {
  asset: AssetDoc;
  baseVersion: number;
  values: AssetFormValues;
  savedAt: string;
}): { name: string; json: string } {
  const { asset, values } = input;
  const { extension } = splitFilename(asset.filename);
  const body = {
    asset: asset.id,
    base_version: input.baseVersion,
    saved_at: input.savedAt,
    filename: extension === "" ? values.filename : `${values.filename}.${extension}`,
    folder: values.folder,
    credit: values.credit,
    focal_point: values.focal_point,
    alt: values.alt,
  };
  return {
    name: `${values.filename === "" ? asset.id : values.filename}-changes.json`,
    json: `${JSON.stringify(body, null, 2)}\n`,
  };
}

export type AssetSaveState = "idle" | "saving" | "saved" | "failed";

export interface AssetFormState {
  values: AssetFormValues;
  base: AssetFormValues;
  baseVersion: number;
  dirty: boolean;
  save: AssetSaveState;
  /** The server's problems by input path (`filename`, `credit`, `meta.demo-en.alt`). */
  problems: Readonly<Record<string, FieldProblem>>;
}

export interface AssetFormOptions {
  asset: AssetDoc;
  data: AdminData;
  /** The form saved: the asset as the last action returned it. */
  onSaved?: (asset: AssetDoc) => void;
  /** Nothing differs from the loaded asset. */
  onNoChanges?: () => void;
  /** A save failed for a reason the form does not show itself; `retry` runs it again. */
  onFailed?: (error: AdminError, retry: () => void) => void;
  /** Where the conflict flow's toasts go ("Merged. Review and save."). */
  toasts?: { success(text: string): void };
}

export interface AssetForm {
  readonly asset: () => AssetDoc;
  /** The conflict flow of a stale save, and the trashed dialog of a save into the trash. */
  readonly conflict: Conflict<AssetTheirs>;
  getState: () => AssetFormState;
  subscribe: (listener: () => void) => () => void;
  set<K extends keyof AssetFormValues>(name: K, value: AssetFormValues[K]): void;
  setAlt(site: string, value: string): void;
  /** "Save": UpdateAsset with the changed members and the loaded version, then MoveAsset. */
  save(): Promise<boolean>;
  /** A newer copy of the asset (the screen reloaded): taken as the base when the form is clean. */
  load(asset: AssetDoc): void;
  destroy(): void;
}

/** The UpdateAsset input for what differs between `values` and `base`; `null` when nothing does. */
function updateInput(
  asset: AssetDoc,
  values: AssetFormValues,
  base: AssetFormValues,
  version: number,
): ActionAssetUpdateInput.Root | null {
  const input: ActionAssetUpdateInput.Root = { asset: asset.id, base_version: version };
  let changed = false;
  if (values.filename !== base.filename) {
    const { extension } = splitFilename(asset.filename);
    input.filename = extension === "" ? values.filename : `${values.filename}.${extension}`;
    changed = true;
  }
  if (values.credit !== base.credit) {
    input.credit = values.credit;
    changed = true;
  }
  if (values.focal_point !== null && !equal(values.focal_point, base.focal_point)) {
    input.focal_point = { ...values.focal_point };
    changed = true;
  }
  const meta: NonNullable<ActionAssetUpdateInput.Root["meta"]> = {};
  for (const [site, alt] of Object.entries(values.alt)) {
    if (alt !== (base.alt[site] ?? "")) meta[site] = { alt };
  }
  if (Object.keys(meta).length > 0) {
    input.meta = meta;
    changed = true;
  }
  return changed ? input : null;
}

/** The asset form over a loaded asset. */
export function createAssetForm(options: AssetFormOptions): AssetForm {
  const { data } = options;
  let asset = options.asset;
  const initial = valuesOf(asset);
  const api = new FormApi<
    AssetFormValues,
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
  >({ defaultValues: initial });
  const unmount = api.mount();
  let state: AssetFormState = {
    values: initial,
    base: initial,
    baseVersion: asset.version,
    dirty: false,
    save: "idle",
    problems: {},
  };
  const listeners = new Set<() => void>();
  const update = (patch: Partial<AssetFormState>) => {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  };
  const subscription = api.store.subscribe(() => {
    const values = api.state.values;
    if (values === state.values) return;
    // A changed input drops the server's problem on it.
    const problems: Record<string, FieldProblem> = {};
    for (const [path, problem] of Object.entries(state.problems)) {
      const [first, site] = path.split(".");
      const same =
        first === "meta"
          ? values.alt[site ?? ""] === state.values.alt[site ?? ""]
          : equal(
              values[(first ?? "") as keyof AssetFormValues],
              state.values[(first ?? "") as keyof AssetFormValues],
            );
      if (same) problems[path] = problem;
    }
    update({ values, dirty: !equal(values, state.base), problems });
  });

  const setValues = (values: AssetFormValues) => {
    for (const name of Object.keys(values) as (keyof AssetFormValues)[]) {
      api.setFieldValue(name, values[name], { dontUpdateMeta: true });
    }
  };

  const takeTheirs = (theirs: AssetDoc) => {
    asset = { ...theirs, transforms: theirs.transforms ?? asset.transforms };
  };

  /**
   * A write's result becomes the asset and the base: the values it was sent with, with the file
   * name and folder the server stored (shown in the inputs when they differ).
   */
  const commit = (result: AssetDoc, sent: AssetFormValues) => {
    takeTheirs(result);
    const saved: AssetFormValues = {
      ...sent,
      filename: splitFilename(result.filename).stem,
      folder: result.folder,
    };
    if (saved.filename !== sent.filename)
      api.setFieldValue("filename", saved.filename, { dontUpdateMeta: true });
    if (saved.folder !== sent.folder)
      api.setFieldValue("folder", saved.folder, { dontUpdateMeta: true });
    update({ base: saved, baseVersion: result.version, dirty: !equal(api.state.values, saved) });
  };

  const save = async (): Promise<boolean> => {
    if (state.save === "saving") return false;
    const values = api.state.values;
    const base = state.base;
    const input = updateInput(asset, values, base, state.baseVersion);
    const move = values.folder !== base.folder;
    if (input === null && !move) {
      options.onNoChanges?.();
      return false;
    }
    update({ save: "saving" });
    try {
      // The update is committed before the move starts: a failed move leaves only the folder
      // unsaved, and the retry sends the move alone.
      if (input !== null) {
        commit((await data.dispatch("asset_update", input)).asset, {
          ...values,
          folder: base.folder,
        });
      }
      if (move) {
        const before = state.baseVersion;
        const moved = (
          await data.dispatch("asset_move", { asset: asset.id, folder: values.folder })
        ).asset;
        commit(moved, values);
        // MoveAsset has no version check: a result after the next version holds someone else's
        // save made meanwhile. A clean form takes it as its values and base; a form edited
        // while the move ran keeps the version before the move, so its next save is stale.
        if (moved.version !== before + 1) {
          if (state.dirty) update({ baseVersion: before });
          else rebase(theirsOf(moved), valuesOf(moved));
        }
      }
      update({ save: "saved", problems: {} });
      options.onSaved?.(asset);
      return true;
    } catch (error) {
      const failure =
        error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
      if (failure.kind === "validation_failed") {
        const problems: Record<string, FieldProblem> = {};
        for (const problem of fieldProblems(failure)) problems[problem.path] = problem;
        update({ save: "failed", problems });
        return false;
      }
      update({ save: "failed" });
      if (failure.kind === "stale_version") {
        await conflict.stale(failure);
        return false;
      }
      if (failure.kind === "trashed") {
        conflict.trashed(trashedBy(failure) ?? { actor: null, at: null });
        return false;
      }
      options.onFailed?.(failure, () => {
        void save();
      });
      return false;
    }
  };

  /** Their asset as the new base, with `values` in the form. */
  const rebase = (theirs: AssetTheirs, values: AssetFormValues) => {
    const base = valuesOf(theirs.doc);
    takeTheirs(theirs.doc);
    setValues(values);
    update({
      values: api.state.values,
      base,
      baseVersion: theirs.version,
      dirty: !equal(api.state.values, base),
    });
  };

  const conflictForm: ConflictForm<AssetTheirs> = {
    get base() {
      return { fields: flatten(state.base) };
    },
    get values() {
      return { fields: flatten(api.state.values) };
    },
    get baseVersion() {
      return state.baseVersion;
    },
    get dirty() {
      return state.dirty;
    },
    saving: () => state.save === "saving",
    load(theirs) {
      rebase(theirs, valuesOf(theirs.doc));
      update({ save: "idle", problems: {} });
    },
    merge(merged, theirs) {
      rebase(theirs, unflatten(merged.fields, api.state.values));
    },
    async overwrite(theirs) {
      // "Mine" is only what the user may write: the alt text of every other site is theirs.
      const editable = theirs.doc.editable_meta_sites;
      const their = valuesOf(theirs.doc).alt;
      const alt: Record<string, string> = {};
      for (const [site, text] of Object.entries(api.state.values.alt)) {
        alt[site] = editable.includes(site) ? text : (their[site] ?? "");
      }
      rebase(theirs, { ...api.state.values, alt });
      return save();
    },
    discard(theirs) {
      rebase(theirs, valuesOf(theirs.doc));
      update({ save: "idle", problems: {} });
    },
  };

  const conflict = createConflict<AssetTheirs>({
    form: conflictForm,
    read: async () => theirsOf(await data.read("asset_get", { asset: asset.id })),
    order: () => orderOf(api.state.values),
    toasts: options.toasts,
  });

  const form: AssetForm = {
    asset: () => asset,
    conflict,
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    set(name, value) {
      api.setFieldValue(name, value as never);
    },
    setAlt(site, value) {
      api.setFieldValue("alt", { ...api.state.values.alt, [site]: value });
    },
    save,
    load(next) {
      if (next.version === state.baseVersion && next.id === asset.id) {
        takeTheirs(next);
        return;
      }
      if (state.dirty || state.save === "saving") return;
      takeTheirs(next);
      const values = valuesOf(next);
      setValues(values);
      update({ values: api.state.values, base: values, baseVersion: next.version, dirty: false });
    },
    destroy() {
      subscription.unsubscribe();
      unmount();
    },
  };
  return form;
}

/** The state of an asset form, or a part of it. */
export function useAssetFormState<T>(form: AssetForm, select: (state: AssetFormState) => T): T {
  return useSyncExternalStore(form.subscribe, () => select(form.getState()));
}

/** The asset form of a component, created once over `create`; destroyed when it unmounts. */
export function useAssetForm(create: () => AssetForm): AssetForm {
  const [form] = useState(create);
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

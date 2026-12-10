// The asset form: an asset's file name, folder, credit, focal point and alt text per site.
// TanStack Form holds the values; this module the rest (the asset the edits are based on, dirty
// tracking, the save with its problems, and the conflict flow of a stale save).

import { FormApi } from "@tanstack/react-form";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { AdminData } from "../../data/client";
import type { ActionAssetUpdateInput, ReadAssetGetOutput } from "../../data/contract.gen";
import { AdminError, fieldProblems, staleInfo, type FieldProblem } from "../../data/errors";
import { equal } from "../../lib/equal";
import { classify, merge, type ConflictView } from "../../state/conflict";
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

/** The conflict dialog of a stale save. */
export interface AssetConflict {
  view: ConflictView;
  theirs: AssetDoc;
  actor: unknown;
  at: string | null;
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
  conflict: AssetConflict | null;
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
  /** "Merge changes" applied their version. */
  onMerged?: () => void;
}

export interface AssetForm {
  readonly asset: () => AssetDoc;
  getState: () => AssetFormState;
  subscribe: (listener: () => void) => () => void;
  set<K extends keyof AssetFormValues>(name: K, value: AssetFormValues[K]): void;
  setAlt(site: string, value: string): void;
  /** "Save": UpdateAsset with the changed members and the loaded version, then MoveAsset. */
  save(): Promise<boolean>;
  /** A newer copy of the asset (the screen reloaded): taken as the base when the form is clean. */
  load(asset: AssetDoc): void;
  merge(): void;
  overwrite(): Promise<boolean>;
  discard(): void;
  cancel(): void;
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
    conflict: null,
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
      let result: AssetDoc = asset;
      if (input !== null) result = (await data.dispatch("asset_update", input)).asset;
      if (move) {
        result = (await data.dispatch("asset_move", { asset: asset.id, folder: values.folder }))
          .asset;
      }
      asset = { ...result, transforms: result.transforms ?? asset.transforms };
      const saved: AssetFormValues = {
        ...values,
        filename: splitFilename(result.filename).stem,
        folder: result.folder,
      };
      if (!equal(saved, values))
        setValues({ ...api.state.values, filename: saved.filename, folder: saved.folder });
      update({
        base: saved,
        baseVersion: result.version,
        dirty: !equal(api.state.values, saved),
        save: "saved",
        problems: {},
      });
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
      if (failure.kind === "stale_version") {
        update({ save: "failed" });
        await openConflict(failure);
        return false;
      }
      update({ save: "failed" });
      options.onFailed?.(failure, () => {
        void save();
      });
      return false;
    }
  };

  const openConflict = async (failure: AdminError) => {
    const info = staleInfo(failure);
    let theirs: AssetDoc;
    try {
      theirs = await data.read("asset_get", { asset: asset.id });
    } catch (error) {
      const reason =
        error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
      options.onFailed?.(reason, () => {
        void save();
      });
      return;
    }
    const mine = api.state.values;
    const view = classify(
      { fields: flatten(state.base) },
      { fields: flatten(mine) },
      { fields: flatten(valuesOf(theirs)) },
      orderOf(mine),
    );
    update({
      conflict: {
        view,
        theirs,
        actor: info?.actor ?? theirs.updated_by,
        at: info?.at ?? theirs.updated_at,
      },
    });
  };

  const takeTheirs = (theirs: AssetDoc) => {
    asset = { ...theirs, transforms: theirs.transforms ?? asset.transforms };
  };

  const form: AssetForm = {
    asset: () => asset,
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
    merge() {
      const conflict = state.conflict;
      if (conflict === null) return;
      const theirs = valuesOf(conflict.theirs);
      const mine = api.state.values;
      const merged = unflatten(
        merge({ fields: flatten(mine) }, { fields: flatten(theirs) }, conflict.view).fields,
        mine,
      );
      takeTheirs(conflict.theirs);
      setValues(merged);
      update({
        conflict: null,
        base: theirs,
        baseVersion: conflict.theirs.version,
        values: api.state.values,
        dirty: !equal(api.state.values, theirs),
      });
      options.onMerged?.();
    },
    async overwrite() {
      const conflict = state.conflict;
      if (conflict === null) return false;
      takeTheirs(conflict.theirs);
      update({
        conflict: null,
        base: valuesOf(conflict.theirs),
        baseVersion: conflict.theirs.version,
      });
      return save();
    },
    discard() {
      const conflict = state.conflict;
      if (conflict === null) return;
      const theirs = valuesOf(conflict.theirs);
      takeTheirs(conflict.theirs);
      setValues(theirs);
      update({
        conflict: null,
        base: theirs,
        baseVersion: conflict.theirs.version,
        values: api.state.values,
        dirty: false,
        save: "idle",
        problems: {},
      });
    },
    cancel() {
      update({ conflict: null });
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

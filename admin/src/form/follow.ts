// The follow markers of a leaf form on a site that follows another site of its group: "Not
// translated" and "Differs from {site}". The server compares the two sites' working drafts and
// lists the paths (`leaf.follows`); the admin never compares documents itself. A marker shows only
// while the form's value at its path equals the loaded one, so it disappears as soon as the user
// changes the value.

import { equal } from "../lib/equal";
import { formatFieldPath, parseFieldPath, startsWith } from "./paths";
import type { FieldPath, LeafFormValues } from "./types";

/** `leaf.follows` of `leaf_get`: the followed site and the two lists of paths, in document order. */
export interface FollowState {
  site: string;
  differs: readonly string[];
  untranslated: readonly string[];
}

/** The marker of a field or an item. */
export type FollowMark = "untranslated" | "differs" | null;

/** What the fields of a form on a following site share. */
export interface FollowContext {
  state: FollowState;
  /** The followed site's name: "Differs from {site}", "Use {site} version". */
  siteName: string;
  /**
   * The followed site's current value at `path` (through the same `_uid`s), from its working draft;
   * `{ found: false }` when the path no longer exists there. Rejects when the read fails.
   */
  source(path: FieldPath): Promise<{ found: true; value: unknown } | { found: false }>;
  /** The read of "Use {site} version" failed, or the path no longer exists on the followed site. */
  failed(): void;
}

/** The value at `path` in a document's fields, walking `_uid`s through lists; `found` false when gone. */
export function valueAtPath(
  fields: Readonly<Record<string, unknown>>,
  path: FieldPath,
): { found: true; value: unknown } | { found: false } {
  let current: unknown = fields;
  for (const segment of path) {
    if ("field" in segment) {
      if (typeof current !== "object" || current === null || Array.isArray(current)) {
        return { found: false };
      }
      const object = current as Readonly<Record<string, unknown>>;
      if (!(segment.field in object)) return { found: false };
      current = object[segment.field];
    } else {
      if (!Array.isArray(current)) return { found: false };
      const item = (current as readonly unknown[]).find(
        (candidate) =>
          typeof candidate === "object" &&
          candidate !== null &&
          (candidate as Record<string, unknown>)["_uid"] === segment.uid,
      );
      if (item === undefined) return { found: false };
      current = item;
    }
  }
  return { found: true, value: current };
}

/** Whether the value at `path` is the loaded one: present in both and equal. */
function unchanged(path: FieldPath, values: LeafFormValues, base: LeafFormValues): boolean {
  const now = valueAtPath(values.fields, path);
  const loaded = valueAtPath(base.fields, path);
  return now.found && loaded.found && equal(now.value, loaded.value);
}

/**
 * The marker of the field at `path`: "untranslated" when its path is in `untranslated`, "differs"
 * when it is in `differs`, each only while the form's value there equals the loaded one; else
 * `null`. A pure function of the lists and the two value sets.
 */
export function followMark(
  follows: FollowState | null,
  path: FieldPath,
  values: LeafFormValues,
  base: LeafFormValues,
): FollowMark {
  if (follows === null) return null;
  const key = formatFieldPath(path);
  const mark: FollowMark = follows.untranslated.includes(key)
    ? "untranslated"
    : follows.differs.includes(key)
      ? "differs"
      : null;
  if (mark === null) return null;
  return unchanged(path, values, base) ? mark : null;
}

/**
 * The marker of a block or list item header: the marker of a listed path below the item's path
 * whose value is still the loaded one, "untranslated" before "differs"; also while the item is
 * collapsed.
 */
export function itemMark(
  follows: FollowState | null,
  itemPath: FieldPath,
  values: LeafFormValues,
  base: LeafFormValues,
): FollowMark {
  if (follows === null) return null;
  const below = (list: readonly string[]) =>
    list.some((text) => {
      const path = parseFieldPath(text);
      return (
        path.length > itemPath.length && startsWith(path, itemPath) && unchanged(path, values, base)
      );
    });
  if (below(follows.untranslated)) return "untranslated";
  if (below(follows.differs)) return "differs";
  return null;
}

/** The strings of a JSON list; `[]` for anything else. */
function strings(list: unknown): string[] {
  return Array.isArray(list)
    ? list.filter((entry): entry is string => typeof entry === "string")
    : [];
}

/** The lists of `leaf.follows` as `leaf_get` returns them; `null` for none or `null`. */
export function followStateOf(value: unknown): FollowState | null {
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  return typeof record["site"] === "string"
    ? {
        site: record["site"],
        differs: strings(record["differs"]),
        untranslated: strings(record["untranslated"]),
      }
    : null;
}

/** What `createFollowContext` reads with: the data client's `read`. */
export interface FollowReader {
  read(name: "leaf_get", input: { leaf: string; site: string }): Promise<unknown>;
}

/**
 * The follow context of a form on `leaf`: "Use {site} version" reads `leaf_get` for the followed
 * site at the moment it is used.
 */
export function createFollowContext(options: {
  state: FollowState;
  siteName: string;
  leaf: string;
  data: FollowReader;
  failed: () => void;
}): FollowContext {
  return {
    state: options.state,
    siteName: options.siteName,
    failed: options.failed,
    async source(path) {
      const doc = (await options.data.read("leaf_get", {
        leaf: options.leaf,
        site: options.state.site,
      })) as { fields?: Record<string, unknown> | null };
      return valueAtPath(doc.fields ?? {}, path);
    },
  };
}

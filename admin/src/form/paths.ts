// Field paths: the one module that parses or builds the string form of a path.
//
// The string form joins segments with ".": a field handle, or the `_uid` of a block or list item
// (`blocks.<uid>.heading`). A handle never contains "." or "-" and a `_uid` is a UUID, so a path
// parses without the schema. The slug input's problems carry the path "@slug".

import { SLUG_PATH, type FieldPath, type LeafFormValues, type PathSegment } from "./types";

/** The string form of the slug path in a server problem. */
const SLUG_TEXT = "@slug";

const UUID = /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/;

/** Whether a path is the slug path. */
export function isSlugPath(path: FieldPath): boolean {
  const first = path[0];
  return path.length === 1 && first !== undefined && "field" in first && first.field === "_slug";
}

/** The typed form of a path string. */
export function parseFieldPath(text: string): FieldPath {
  if (text === SLUG_TEXT) return SLUG_PATH;
  if (text === "") return [];
  return text
    .split(".")
    .map((segment): PathSegment => (UUID.test(segment) ? { uid: segment } : { field: segment }));
}

/** The string form of a path. */
export function formatFieldPath(path: FieldPath): string {
  if (isSlugPath(path)) return SLUG_TEXT;
  return path.map((segment) => ("uid" in segment ? segment.uid : segment.field)).join(".");
}

/** A child path: `path` followed by `segment`. */
export function childPath(path: FieldPath, segment: PathSegment): FieldPath {
  return [...path, segment];
}

/**
 * TanStack Form's name of the value at `path` in `values` (`fields.blocks[2].heading`), found by
 * looking each `_uid` up in the current values; `null` when a `_uid` no longer exists or the path
 * names no field.
 */
export function toFormName(path: FieldPath, values: LeafFormValues): string | null {
  if (isSlugPath(path)) return "slug";
  if (path.length === 0) return null;
  let name = "fields";
  let current: unknown = values.fields;
  for (const segment of path) {
    if ("field" in segment) {
      if (typeof current !== "object" || current === null || Array.isArray(current)) return null;
      name = `${name}.${segment.field}`;
      current = (current as Record<string, unknown>)[segment.field];
    } else {
      if (!Array.isArray(current)) return null;
      const index = (current as readonly unknown[]).findIndex(
        (item) =>
          typeof item === "object" &&
          item !== null &&
          (item as Record<string, unknown>)["_uid"] === segment.uid,
      );
      if (index < 0) return null;
      name = `${name}[${String(index)}]`;
      current = (current as readonly unknown[])[index];
    }
  }
  return name;
}

/** Whether `path` starts with `prefix`. */
export function startsWith(path: FieldPath, prefix: FieldPath): boolean {
  if (prefix.length > path.length) return false;
  return prefix.every((segment, index) => {
    const other = path[index];
    if (other === undefined) return false;
    return "uid" in segment
      ? "uid" in other && other.uid === segment.uid
      : "field" in other && other.field === segment.field;
  });
}

// The structural edits of a blocks field or a list of structs: pure functions over the stored
// array. React keys are the `_uid`s; only `newBlock`, `newItem` and `cloneWithNewUids` create one.

import type { BlockDescription, FieldDescription, GroupDescription } from "../../data/schema";
import type { StoredBlock, StoredItem } from "../types";

/** A new identifier: a lowercase version 4 UUID. */
export function newUid(): string {
  return crypto.randomUUID();
}

/**
 * The default value of a field in a new block or item: the default the description gives (what a
 * tolerant read fills in; an embedded struct's default holds its fields' defaults), deep-copied.
 * Nested blocks fields and lists start empty.
 */
function defaultOf(field: FieldDescription): unknown {
  if (field.type === "blocks" || field.type === "list") return [];
  return structuredClone(field.default);
}

function defaults(fields: readonly FieldDescription[]): Record<string, unknown> {
  return Object.fromEntries(fields.map((field) => [field.handle, defaultOf(field)]));
}

/** A new block of a type: a new `_uid`, the type's handle and every field at its default. */
export function newBlock(type: BlockDescription): StoredBlock {
  return { _uid: newUid(), _type: type.handle, ...defaults(type.fields) };
}

/** A new list item of a field group: a new `_uid` and every field at its default. */
export function newItem(struct: GroupDescription): StoredItem {
  return { _uid: newUid(), ...defaults(struct.fields) };
}

/** A deep copy in which every object with a `_uid` key gets a new one. */
export function cloneWithNewUids<T>(value: T): T {
  const copy = (node: unknown): unknown => {
    if (Array.isArray(node)) return node.map(copy);
    if (typeof node !== "object" || node === null) return node;
    const result: Record<string, unknown> = {};
    for (const [key, child] of Object.entries(node)) result[key] = copy(child);
    if ("_uid" in result) result["_uid"] = newUid();
    return result;
  };
  return copy(value) as T;
}

/** `list` with `item` inserted at `index`, clamped to the list's length. */
export function insertAt<T>(list: readonly T[], item: T, index: number): T[] {
  const at = Math.max(0, Math.min(index, list.length));
  return [...list.slice(0, at), item, ...list.slice(at)];
}

/** `list` with the item `uid` moved to `index`, clamped to the list's bounds. */
export function moveTo<T extends { _uid: string }>(
  list: readonly T[],
  uid: string,
  index: number,
): T[] {
  const from = list.findIndex((item) => item["_uid"] === uid);
  if (from < 0) return [...list];
  const item = list[from] as T;
  const rest = [...list.slice(0, from), ...list.slice(from + 1)];
  return insertAt(rest, item, index);
}

/** `list` without the item `uid`, with the removed item and its index (for "Undo"). */
export function removeByUid<T extends { _uid: string }>(
  list: readonly T[],
  uid: string,
): { list: T[]; removed: T; index: number } {
  const index = list.findIndex((item) => item["_uid"] === uid);
  if (index < 0) throw new Error(`no item ${uid}`);
  return {
    list: [...list.slice(0, index), ...list.slice(index + 1)],
    removed: list[index] as T,
    index,
  };
}

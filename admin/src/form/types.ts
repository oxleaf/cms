// The shapes of the form layer: the stored document, field paths and problems. `model.ts`
// re-exports them; modules that need only the shapes import them from here.

/** Field handle → stored value, in the shapes of the content model. */
export type Fields = Record<string, unknown>;

/** The values of a leaf form. */
export interface LeafFormValues {
  slug: string;
  fields: Fields;
}

/** One step of a field path: a field handle, or the `_uid` of a block or list item. */
export type PathSegment = { field: string } | { uid: string };

/** The typed form of a field path. */
export type FieldPath = readonly PathSegment[];

/** The slug input; no field handle starts with "_". */
export const SLUG_PATH: FieldPath = [{ field: "_slug" }];

export type Tier = "save" | "publish";

/** A problem of a value: a message key with its arguments, at a path. */
export interface Problem {
  path: FieldPath;
  key: string;
  /** Numbers, strings or null, as the server sends them. */
  args: Record<string, string | number | null>;
  tier: Tier;
  origin: "client" | "server";
}

/** A stored block: its identifier, its type and its fields. */
export interface StoredBlock {
  _uid: string;
  _type: string;
  [field: string]: unknown;
}

/** A stored list item: its identifier and its fields. */
export interface StoredItem {
  _uid: string;
  [field: string]: unknown;
}

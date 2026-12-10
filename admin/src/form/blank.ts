// The document of a new leaf.

import type { ContentTypeDescription } from "../data/schema";
import type { Fields } from "./types";

/** A new document of a content type: every field at its default; blocks and lists empty. */
export function blankFields(type: ContentTypeDescription | null): Fields {
  return Object.fromEntries(
    (type?.fields ?? []).map((field) => [
      field.handle,
      field.type === "blocks" || field.type === "list" ? [] : structuredClone(field.default),
    ]),
  );
}

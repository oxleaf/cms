// The labels of a field path, for the error summary: "Blocks › Columns › Columns".

import {
  blockOf,
  contentTypeOf,
  groupOf,
  type FieldDescription,
  type SchemaDescription,
  stringOption,
} from "../../data/schema";
import { pickLabel, t, type Language } from "../../i18n";
import type { FieldPath, Fields } from "../types";

/**
 * One label per segment of `path` in `fields`: the field's label for a field segment, the block
 * type's label for a `_uid` inside a blocks field, nothing for a `_uid` inside a list of structs.
 * A `_uid` that is not in the values yields the text of `relation.missing`.
 */
export function pathLabels(
  path: FieldPath,
  schema: SchemaDescription,
  contentType: string,
  language: Language,
  fields: Fields,
): string[] {
  const labels: string[] = [];
  let available: readonly FieldDescription[] = contentTypeOf(schema, contentType)?.fields ?? [];
  let field: FieldDescription | null = null;
  let value: unknown = fields;
  for (const segment of path) {
    if ("field" in segment) {
      field = available.find((candidate) => candidate.handle === segment.field) ?? null;
      labels.push(field === null ? segment.field : pickLabel(field.label, language));
      value =
        typeof value === "object" && value !== null && !Array.isArray(value)
          ? (value as Record<string, unknown>)[segment.field]
          : undefined;
      if (field?.type === "struct") {
        available = groupOf(schema, stringOption(field, "group"))?.fields ?? [];
      }
      continue;
    }
    const item = Array.isArray(value)
      ? (value as readonly unknown[]).find(
          (candidate) =>
            typeof candidate === "object" &&
            candidate !== null &&
            (candidate as Record<string, unknown>)["_uid"] === segment.uid,
        )
      : undefined;
    if (item === undefined || typeof item !== "object" || item === null) {
      labels.push(t("relation.missing"));
      return labels;
    }
    value = item;
    if (field?.type === "list") {
      available = groupOf(schema, stringOption(field, "group"))?.fields ?? [];
      continue;
    }
    const type = (item as Record<string, unknown>)["_type"];
    const block = typeof type === "string" ? blockOf(schema, type) : null;
    labels.push(block === null ? String(type) : pickLabel(block.label, language));
    available = block?.fields ?? [];
  }
  return labels;
}

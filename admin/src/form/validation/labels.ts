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
 * type's label for a `_uid` inside a blocks field, "Row 2" for a `_uid` inside a list shown as a table,
 * whose rows are numbered, and nothing for one inside another list of structs.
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
    const row = Array.isArray(value) ? value.indexOf(item) + 1 : 0;
    value = item;
    if (field?.type === "list") {
      if (field.options["table"] === true) labels.push(t("table.rowNumber", { n: row }));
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

/**
 * One label per segment of a schema path (content-model.md: block `_uid`s replaced by their block
 * type handles, list item `_uid`s removed), read without the document: a field segment gives the
 * field's label, and the segment after a blocks field is a block type handle and gives the block
 * type's label. An unknown handle gives the handle itself.
 */
export function schemaPathLabels(
  schemaPath: string,
  schema: SchemaDescription,
  contentType: string,
  language: Language,
): string[] {
  const labels: string[] = [];
  let available: readonly FieldDescription[] = contentTypeOf(schema, contentType)?.fields ?? [];
  let blocks = false;
  for (const segment of schemaPath === "" ? [] : schemaPath.split(".")) {
    if (blocks) {
      blocks = false;
      const block = blockOf(schema, segment);
      labels.push(block === null ? segment : pickLabel(block.label, language));
      available = block?.fields ?? [];
      continue;
    }
    const field = available.find((candidate) => candidate.handle === segment) ?? null;
    labels.push(field === null ? segment : pickLabel(field.label, language));
    if (field?.type === "blocks") blocks = true;
    else if (field?.type === "struct" || field?.type === "list") {
      available = groupOf(schema, stringOption(field, "group"))?.fields ?? [];
    } else available = [];
  }
  return labels;
}

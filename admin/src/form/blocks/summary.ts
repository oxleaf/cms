// The one-line summary of a block or list item, shown in its header.

import {
  blockOf,
  groupOf,
  type FieldDescription,
  type GroupDescription,
  type SchemaDescription,
  stringOption,
} from "../../data/schema";
import { currentLanguage, pickLabel } from "../../i18n";
import type { RefStore } from "../refs";
import type { StoredBlock, StoredItem } from "../types";

/** The longest summary. */
const MAX_SUMMARY = 60;

type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * The plain text of a rich text value: the texts of its text nodes in document order, one line
 * feed per hard break and one between two text blocks.
 */
export function richTextPlain(value: unknown): string {
  const blocks: string[] = [];
  const inline = (node: unknown): string => {
    if (!isObject(node)) return "";
    if (node["type"] === "text") return typeof node["text"] === "string" ? node["text"] : "";
    if (node["type"] === "hardBreak") return "\n";
    const children = node["content"];
    return Array.isArray(children) ? children.map(inline).join("") : "";
  };
  const visit = (node: unknown) => {
    if (!isObject(node)) return;
    const type = node["type"];
    if (type === "paragraph" || type === "heading" || type === "codeBlock") {
      const text = inline(node);
      if (text !== "") blocks.push(text);
      return;
    }
    const children = node["content"];
    if (Array.isArray(children)) for (const child of children) visit(child);
  };
  visit(value);
  return blocks.join("\n");
}

function truncate(text: string): string {
  if (text.length <= MAX_SUMMARY) return text;
  let out = "";
  let count = 0;
  for (const character of text) {
    if (count === MAX_SUMMARY) break;
    out += character;
    count += 1;
  }
  return out;
}

function nested(field: FieldDescription, schema: SchemaDescription): readonly FieldDescription[] {
  return field.type === "struct"
    ? (groupOf(schema, stringOption(field, "group"))?.fields ?? [])
    : [];
}

/** The fields of a block or list item object. */
function fieldsOf(
  item: Json,
  field: FieldDescription,
  schema: SchemaDescription,
): readonly FieldDescription[] {
  if (field.type === "list") return groupOf(schema, stringOption(field, "group"))?.fields ?? [];
  const type = item["_type"];
  return typeof type === "string" ? (blockOf(schema, type)?.fields ?? []) : [];
}

/**
 * The first non-empty text or rich text value or title of a video: own fields in order, then nested
 * blocks.
 */
function firstText(
  fields: readonly FieldDescription[],
  object: Json,
  schema: SchemaDescription,
): string | null {
  for (const field of fields) {
    const value = object[field.handle];
    if (field.type === "text" && typeof value === "string" && value.trim() !== "") return value;
    if (field.type === "rich-text") {
      const plain = richTextPlain(value);
      if (plain.trim() !== "") return plain;
    }
    if (field.type === "embed" && isObject(value)) {
      const title = value["title"];
      if (typeof title === "string" && title.trim() !== "") return title;
    }
    if (field.type === "struct" && isObject(value)) {
      const text = firstText(nested(field, schema), value, schema);
      if (text !== null) return text;
    }
  }
  for (const field of fields) {
    const value = object[field.handle];
    if ((field.type !== "blocks" && field.type !== "list") || !Array.isArray(value)) continue;
    for (const item of value as readonly unknown[]) {
      if (!isObject(item)) continue;
      const text = firstText(fieldsOf(item, field, schema), item, schema);
      if (text !== null) return text;
    }
  }
  return null;
}

/** The first asset identifier, in the same order. */
function firstAsset(
  fields: readonly FieldDescription[],
  object: Json,
  schema: SchemaDescription,
): string | null {
  for (const field of fields) {
    const value = object[field.handle];
    if (field.type === "asset") {
      const first = Array.isArray(value) ? (value as readonly unknown[])[0] : value;
      if (typeof first === "string") return first;
    }
    if (field.type === "struct" && isObject(value)) {
      const asset = firstAsset(nested(field, schema), value, schema);
      if (asset !== null) return asset;
    }
  }
  for (const field of fields) {
    const value = object[field.handle];
    if ((field.type !== "blocks" && field.type !== "list") || !Array.isArray(value)) continue;
    for (const item of value as readonly unknown[]) {
      if (!isObject(item)) continue;
      const asset = firstAsset(fieldsOf(item, field, schema), item, schema);
      if (asset !== null) return asset;
    }
  }
  return null;
}

/**
 * The summary of a block: the first non-empty text or rich text value or title of a video found
 * depth-first (its own fields in order, then nested blocks), else the first asset's filename, else the block's label;
 * at most 60 characters.
 */
export function blockSummary(
  block: StoredBlock,
  schema: SchemaDescription,
  refs: RefStore,
): string {
  const description = blockOf(schema, block["_type"]);
  const fields = description?.fields ?? [];
  const text = firstText(fields, block, schema);
  if (text !== null) return truncate(text);
  const asset = firstAsset(fields, block, schema);
  const filename = asset === null ? undefined : refs.assets.get(asset)?.filename;
  if (typeof filename === "string" && filename !== "") return truncate(filename);
  return truncate(
    description === null ? block["_type"] : pickLabel(description.label, currentLanguage()),
  );
}

/** The summary of a list item: its first non-empty text field, else the group's label. */
export function itemSummary(item: StoredItem, group: GroupDescription): string {
  for (const field of group.fields) {
    const value = item[field.handle];
    if (field.type === "text" && typeof value === "string" && value.trim() !== "")
      return truncate(value);
  }
  return truncate(pickLabel(group.label, currentLanguage()));
}

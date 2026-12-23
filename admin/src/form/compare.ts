// The revision compare view, computed in the browser from two documents.

import { diffWordsWithSpace } from "diff";
import {
  blockOf,
  contentTypeOf,
  groupOf,
  type FieldDescription,
  type SchemaDescription,
  stringOption,
} from "../data/schema";
import { pickLabel, t } from "../i18n";
import { formatDate, formatDateTime, formatNumber } from "../i18n/format";
import { equal } from "../lib/equal";
import { blockSummary, itemSummary, richTextPlain } from "./blocks/summary";
import { embedLink, embedOf } from "./embed";
import type { RefStore } from "./refs";
import type { Fields, StoredBlock, StoredItem } from "./types";

export type FieldDiff =
  | { kind: "text"; label: string; parts: { op: "equal" | "del" | "ins"; text: string }[] }
  | { kind: "value"; label: string; from: string; to: string }
  | {
      kind: "blocks";
      label: string;
      rows: {
        marker: "added" | "removed" | "moved" | "changed" | "same";
        block: string;
        summary: string;
        /**
         * For a `changed` row whose text values changed: their word diff, from → to. Without it
         * the row shows `fromSummary` on the old side and `summary` on the new side.
         */
        parts?: { op: "equal" | "del" | "ins"; text: string }[];
        /** For a `changed` row without `parts`: the item's summary in `from`. */
        fromSummary?: string;
      }[];
    }
  | { kind: "group"; label: string; fields: FieldDiff[] };

type Language = "en" | "nl";
type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function textOf(field: FieldDescription, value: unknown): string {
  if (field.type === "rich-text") return richTextPlain(value);
  return typeof value === "string" ? value : "";
}

function wordDiff(from: string, to: string): { op: "equal" | "del" | "ins"; text: string }[] {
  return diffWordsWithSpace(from, to).map((change) => ({
    op: change.added ? ("ins" as const) : change.removed ? ("del" as const) : ("equal" as const),
    text: change.value,
  }));
}

function textDiff(label: string, from: string, to: string): FieldDiff {
  return { kind: "text", label, parts: wordDiff(from, to) };
}

/**
 * The text values of a block or list item, depth-first through its nested blocks, lists and
 * structs, one per line: what a changed row's word diff compares.
 */
function itemText(
  item: Json,
  fields: readonly FieldDescription[],
  schema: SchemaDescription,
): string {
  const lines: string[] = [];
  const visit = (value: Json, list: readonly FieldDescription[]) => {
    for (const field of list) {
      const entry = value[field.handle];
      if (field.type === "text" || field.type === "email" || field.type === "rich-text") {
        const text = textOf(field, entry);
        if (text !== "") lines.push(text);
      } else if (field.type === "struct") {
        const group = groupOf(schema, stringOption(field, "group"));
        if (isObject(entry) && group !== null) visit(entry, group.fields);
      } else if (field.type === "blocks" || field.type === "list") {
        const group = field.type === "list" ? groupOf(schema, stringOption(field, "group")) : null;
        for (const nested of itemsOf(entry)) {
          const nestedFields =
            field.type === "list"
              ? (group?.fields ?? [])
              : (blockOf(schema, String(nested["_type"]))?.fields ?? []);
          visit(nested, nestedFields);
        }
      }
    }
  };
  visit(item, fields);
  return lines.join("\n");
}

function leafTitle(id: unknown, refs: RefStore): string {
  if (typeof id !== "string") return "";
  const summary = refs.leaves.get(id);
  if (summary === null) return t("relation.missing");
  return typeof summary?.title === "string" ? summary.title : id;
}

function assetName(id: unknown, refs: RefStore): string {
  if (typeof id !== "string") return "";
  const summary = refs.assets.get(id);
  if (summary === null) return t("relation.missing");
  return typeof summary?.filename === "string" ? summary.filename : id;
}

function linkTarget(value: Json, refs: RefStore): string {
  if (value["type"] === "asset") return assetName(value["asset"], refs);
  if (value["type"] === "page") {
    const suffix = typeof value["suffix"] === "string" ? value["suffix"] : "";
    return leafTitle(value["leaf"], refs) + suffix;
  }
  const raw = value[String(value["type"])];
  return typeof raw === "string" ? raw : "";
}

function optionLabel(field: FieldDescription, value: unknown, language: Language): string {
  const options =
    (field.options["options"] as readonly { value: string; label: { en: string } }[] | undefined) ??
    [];
  const option = options.find((candidate) => candidate.value === value);
  return option === undefined
    ? typeof value === "string"
      ? value
      : ""
    : pickLabel(option.label, language);
}

/** A value as the compare view shows it. */
function formatted(
  field: FieldDescription,
  value: unknown,
  refs: RefStore,
  language: Language,
): string {
  if (value === null || value === undefined) return "";
  switch (field.type) {
    case "number":
      return typeof value === "number" ? formatNumber(value) : "";
    case "boolean":
      return value === true ? t("common.yes") : t("common.no");
    case "date-time":
      if (typeof value !== "string") return "";
      return field.options["precision"] === "date" ? formatDate(value) : formatDateTime(value);
    case "select":
      return optionLabel(field, value, language);
    case "multi-select":
      return Array.isArray(value)
        ? value.map((entry) => optionLabel(field, entry, language)).join(", ")
        : "";
    case "relation":
      return (Array.isArray(value) ? value : [value]).map((id) => leafTitle(id, refs)).join(", ");
    case "asset":
      return (Array.isArray(value) ? value : [value]).map((id) => assetName(id, refs)).join(", ");
    case "link": {
      if (!isObject(value)) return "";
      const target = linkTarget(value, refs);
      const text =
        typeof value["text"] === "string" && value["text"] !== "" ? ` (${value["text"]})` : "";
      const tab = value["new_tab"] === true ? ` · ${t("link.newTab")}` : "";
      return `${target}${text}${tab}`;
    }
    case "embed": {
      const embed = embedOf(value);
      if (embed === null) return "";
      const poster = embed.poster?.source === "custom" ? assetName(embed.poster.asset, refs) : "";
      return [embed.title, embedLink(embed), embed.caption, poster].filter(Boolean).join(" · ");
    }
    default:
      return typeof value === "string" ? value : JSON.stringify(value);
  }
}

/**
 * The longest increasing subsequence of `positions` (indices into it); among several, the one that
 * keeps the smaller index at their first difference.
 */
function longestIncreasing(positions: readonly number[]): Set<number> {
  const length = positions.map(() => 1);
  for (let i = positions.length - 1; i >= 0; i -= 1) {
    for (let j = i + 1; j < positions.length; j += 1) {
      if ((positions[j] as number) > (positions[i] as number)) {
        length[i] = Math.max(length[i] as number, (length[j] as number) + 1);
      }
    }
  }
  const kept = new Set<number>();
  let remaining = Math.max(0, ...length);
  let last = -Infinity;
  for (let i = 0; i < positions.length && remaining > 0; i += 1) {
    if (length[i] === remaining && (positions[i] as number) > last) {
      kept.add(i);
      last = positions[i] as number;
      remaining -= 1;
    }
  }
  return kept;
}

/** The items of a blocks or list value that have a `_uid`. */
function itemsOf(value: unknown): StoredItem[] {
  return Array.isArray(value)
    ? (value as readonly unknown[]).filter(
        (item): item is StoredItem => isObject(item) && typeof item["_uid"] === "string",
      )
    : [];
}

function blocksDiff(
  field: FieldDescription,
  label: string,
  from: unknown,
  to: unknown,
  schema: SchemaDescription,
  refs: RefStore,
  language: Language,
): FieldDiff {
  const list = field.type === "list";
  const group = list ? groupOf(schema, stringOption(field, "group")) : null;
  const before = itemsOf(from);
  const after = itemsOf(to);
  const describe = (item: StoredItem) => {
    if (list) {
      return {
        block: group === null ? "" : pickLabel(group.label, language),
        summary: group === null ? "" : itemSummary(item, group),
      };
    }
    const block = blockOf(schema, String(item["_type"]));
    return {
      block: block === null ? String(item["_type"]) : pickLabel(block.label, language),
      summary: blockSummary(item as StoredBlock, schema, refs),
    };
  };
  const fieldsOf = (item: StoredItem): readonly FieldDescription[] =>
    list ? (group?.fields ?? []) : (blockOf(schema, String(item["_type"]))?.fields ?? []);

  const fromIndex = new Map(before.map((item, index) => [item["_uid"], index]));
  const toIndex = new Map(after.map((item, index) => [item["_uid"], index]));
  const common = before.filter((item) => toIndex.has(item["_uid"]));
  const kept = longestIncreasing(common.map((item) => toIndex.get(item["_uid"]) as number));
  const inOrder = new Set(common.filter((_, index) => kept.has(index)).map((item) => item["_uid"]));

  type Row = Extract<FieldDiff, { kind: "blocks" }>["rows"][number] & { uid: string };
  const rows: Row[] = after.map((item) => {
    const old = fromIndex.get(item["_uid"]);
    let marker: Row["marker"] = "added";
    const previous = old === undefined ? undefined : before[old];
    if (previous !== undefined) {
      if (!equal(previous, item)) marker = "changed";
      else marker = inOrder.has(item["_uid"]) ? "same" : "moved";
    }
    if (marker === "changed" && previous !== undefined) {
      const parts = wordDiff(
        itemText(previous, fieldsOf(previous), schema),
        itemText(item, fieldsOf(item), schema),
      );
      // Only an asset, relation, link, number or the like changed: the summaries say what.
      if (parts.every((part) => part.op === "equal")) {
        return {
          marker,
          uid: item["_uid"],
          ...describe(item),
          fromSummary: describe(previous).summary,
        };
      }
      return { marker, uid: item["_uid"], ...describe(item), parts };
    }
    return { marker, uid: item["_uid"], ...describe(item) };
  });
  before.forEach((item, index) => {
    if (toIndex.has(item["_uid"])) return;
    const previous = before[index - 1];
    const at = previous === undefined ? -1 : rows.findIndex((row) => row.uid === previous["_uid"]);
    rows.splice(at + 1, 0, { marker: "removed", uid: item["_uid"], ...describe(item) });
  });
  return { kind: "blocks", label, rows: rows.map(({ uid: _uid, ...row }) => row) };
}

function diffOf(
  field: FieldDescription,
  from: unknown,
  to: unknown,
  schema: SchemaDescription,
  refs: RefStore,
  language: Language,
): FieldDiff {
  const label = pickLabel(field.label, language);
  switch (field.type) {
    case "text":
    case "email":
    case "rich-text":
      return textDiff(label, textOf(field, from), textOf(field, to));
    case "blocks":
    case "list":
      return blocksDiff(field, label, from, to, schema, refs, language);
    case "struct": {
      const group = groupOf(schema, stringOption(field, "group"));
      const before = isObject(from) ? from : {};
      const after = isObject(to) ? to : {};
      return {
        kind: "group",
        label,
        fields: (group?.fields ?? []).map((nested) =>
          diffOf(nested, before[nested.handle], after[nested.handle], schema, refs, language),
        ),
      };
    }
    default:
      return {
        kind: "value",
        label,
        from: formatted(field, from, refs, language),
        to: formatted(field, to, refs, language),
      };
  }
}

/**
 * One entry per field of the content type, in schema order: whether it changed and how. With
 * `from` equal to `null` (the first revision) nothing is compared and no entry is changed.
 */
export function compareDocuments(
  from: Fields | null,
  to: Fields,
  schema: SchemaDescription,
  contentType: string,
  refs: RefStore,
  language: Language,
): { field: string; changed: boolean; diff: FieldDiff }[] {
  const fields = contentTypeOf(schema, contentType)?.fields ?? [];
  return fields.map((field) => {
    const before = from === null ? to[field.handle] : from[field.handle];
    return {
      field: field.handle,
      changed: from !== null && !equal(before, to[field.handle]),
      diff: diffOf(field, before, to[field.handle], schema, refs, language),
    };
  });
}

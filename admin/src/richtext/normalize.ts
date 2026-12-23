// The canonical form of a rich text document, as the server writes it, for comparing two values;
// and the link of a `link` mark reduced to the members of its type. Pure: no editor code.

import { embedOf } from "../form/embed";
import { DEFAULT_MARK_ORDER } from "./profile";

type Json = Record<string, unknown>;

/** The empty rich text value: one empty paragraph. */
export const EMPTY_DOC: Readonly<Json> = Object.freeze({
  type: "doc",
  content: Object.freeze([Object.freeze({ type: "paragraph" })]),
});

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

const UUID = /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/;

const BLANK = /^[\t\n\r ]+|[\t\n\r ]+$/g;

/**
 * A `link` mark's attributes as a link object of its type, with lowercase identifiers and
 * trimmed targets. `null` when the attributes name no complete link.
 */
export function linkOfMark(attrs: unknown): Json | null {
  if (!isObject(attrs)) return null;
  const target = (member: string): string | null => {
    const value = attrs[member];
    if (typeof value !== "string") return null;
    const trimmed = value.replace(BLANK, "");
    return trimmed === "" ? null : trimmed;
  };
  switch (attrs["type"]) {
    case "page": {
      const leaf = target("leaf");
      if (leaf === null || !UUID.test(leaf)) return null;
      const suffix = target("suffix");
      return {
        type: "page",
        leaf: leaf.toLowerCase(),
        ...(suffix === null ? {} : { suffix }),
        ...(attrs["new_tab"] === true ? { new_tab: true } : {}),
      };
    }
    case "asset": {
      const asset = target("asset");
      return asset !== null && UUID.test(asset)
        ? { type: "asset", asset: asset.toLowerCase(), new_tab: attrs["new_tab"] === true }
        : null;
    }
    case "url": {
      const url = target("url");
      return url === null ? null : { type: "url", url, new_tab: attrs["new_tab"] === true };
    }
    case "email": {
      const email = target("email");
      return email === null ? null : { type: "email", email };
    }
    case "phone": {
      const phone = target("phone");
      return phone === null ? null : { type: "phone", phone };
    }
    default:
      return null;
  }
}

/** An integer attribute as it is; anything else as it is, or `null` when missing. */
function whole(value: unknown): unknown {
  return typeof value === "number" && Number.isInteger(value) ? value : (value ?? null);
}

/** The attributes a node type has, with their defaults; `null` for a type without attributes. */
function attributes(type: string, attrs: unknown): Json | null {
  const raw = isObject(attrs) ? attrs : {};
  switch (type) {
    case "heading":
      return { level: whole(raw["level"]) };
    case "orderedList":
      return { start: raw["start"] === undefined ? 1 : whole(raw["start"]) };
    case "codeBlock":
      return { language: raw["language"] ?? null };
    case "image": {
      const asset = raw["asset"];
      return {
        asset:
          typeof asset === "string" && UUID.test(asset) ? asset.toLowerCase() : (asset ?? null),
      };
    }
    case "embed":
      return { ...(embedOf(raw) ?? raw) };
    default:
      return null;
  }
}

function markSet(marks: unknown, order: readonly string[]): Json[] {
  if (!Array.isArray(marks)) return [];
  const rank = (name: string) => {
    const index = order.indexOf(name);
    return index < 0 ? Number.MAX_SAFE_INTEGER : index;
  };
  const set = (marks as unknown[])
    .filter(isObject)
    .filter((mark): mark is Json & { type: string } => typeof mark["type"] === "string")
    .map((mark, index) => ({ mark, index, rank: rank(mark.type) }))
    .sort((a, b) => a.rank - b.rank || a.index - b.index);
  const kept: string[] = [];
  const out: Json[] = [];
  for (const { mark } of set) {
    if (kept.includes(mark.type)) continue;
    kept.push(mark.type);
    if (mark.type === "link") {
      out.push({ type: "link", attrs: linkOfMark(mark["attrs"]) ?? mark["attrs"] ?? null });
    } else {
      out.push({ type: mark.type });
    }
  }
  return out;
}

function node(value: unknown, order: readonly string[]): Json | null {
  if (!isObject(value)) return null;
  const type = value["type"];
  if (typeof type !== "string") return null;
  const out: Json = { type };
  const attrs = attributes(type, value["attrs"]);
  if (attrs !== null) out["attrs"] = attrs;
  if (type === "text") {
    const raw = value["text"];
    const text = (typeof raw === "string" ? raw : "").replace(/\r\n?/g, "\n");
    if (text === "") return null;
    const marks = markSet(value["marks"], order);
    if (marks.length > 0) out["marks"] = marks;
    out["text"] = text;
    return out;
  }
  const children = content(value["content"], order);
  if (children.length > 0) out["content"] = children;
  return out;
}

function sameMarks(a: unknown, b: unknown): boolean {
  return JSON.stringify(a ?? []) === JSON.stringify(b ?? []);
}

function content(children: unknown, order: readonly string[]): Json[] {
  if (!Array.isArray(children)) return [];
  const out: Json[] = [];
  for (const child of children as unknown[]) {
    const next = node(child, order);
    if (next === null) continue;
    const previous = out[out.length - 1];
    if (
      previous !== undefined &&
      previous["type"] === "text" &&
      next["type"] === "text" &&
      sameMarks(previous["marks"], next["marks"])
    ) {
      previous["text"] = `${String(previous["text"])}${String(next["text"])}`;
    } else {
      out.push(next);
    }
  }
  return out;
}

/**
 * The canonical form of a rich text value, for equality only: marks sorted by the mark order and
 * deduplicated, a link mark's attributes as its link object, adjacent text nodes with equal marks
 * merged, empty text nodes dropped, line endings as `\n`, and each node with exactly the members
 * and attributes the stored form has. `null` and a document without content are the empty value.
 */
export function normalizeDoc(
  doc: unknown,
  markOrder: readonly string[] = DEFAULT_MARK_ORDER,
): Json {
  const root = node(doc, markOrder);
  if (root === null) return structuredClone(EMPTY_DOC) as Json;
  if (root["content"] === undefined) root["content"] = [{ type: "paragraph" }];
  return root;
}

/** Whether a value has the shape of a rich text document (and nothing else). */
export function isRichTextDoc(value: unknown): value is Json {
  if (!isObject(value) || value["type"] !== "doc") return false;
  return Object.keys(value).every((key) =>
    ["type", "content", "attrs", "marks", "text"].includes(key),
  );
}

/**
 * The editor's document as the form stores it: each `link` mark's attributes reduced to the
 * members of its link type. Nothing else changes.
 */
export function withLinkObjects<T>(doc: T): T {
  const visit = (value: unknown): unknown => {
    if (Array.isArray(value)) return (value as unknown[]).map(visit);
    if (!isObject(value)) return value;
    const out: Json = {};
    for (const [key, child] of Object.entries(value)) {
      if (key === "marks" && Array.isArray(child)) {
        out[key] = (child as unknown[]).map((mark) =>
          isObject(mark) && mark["type"] === "link"
            ? { ...mark, attrs: linkOfMark(mark["attrs"]) ?? mark["attrs"] }
            : mark,
        );
      } else {
        out[key] = visit(child);
      }
    }
    return out;
  };
  return visit(doc) as T;
}

/** Whether a document has no text and no leaf node (an image, a video, a hard break, a rule). */
export function isBlankDoc(doc: unknown): boolean {
  const visit = (value: unknown): boolean => {
    if (!isObject(value)) return true;
    const type = value["type"];
    if (type === "text") return typeof value["text"] !== "string" || value["text"] === "";
    if (["image", "embed", "hardBreak", "horizontalRule"].includes(String(type))) return false;
    const children = value["content"];
    return Array.isArray(children) ? (children as unknown[]).every(visit) : true;
  };
  return visit(doc);
}

import { deepEqual, isObject, own, string, type JsonObject } from "../json.js";

/** The deepest level below `doc` a node may sit at; a deeper node is dropped with its subtree. */
export const RICH_TEXT_MAX_DEPTH = 32;

const NODE_TYPES = new Set([
  "paragraph",
  "heading",
  "blockquote",
  "bulletList",
  "orderedList",
  "listItem",
  "codeBlock",
  "horizontalRule",
  "hardBreak",
  "image",
  "embed",
  "table",
  "tableRow",
  "tableHeader",
  "tableCell",
]);

const MARK_TYPES = new Set(["bold", "italic", "underline", "strike", "code", "link"]);

const BLOCK_CHILDREN = new Set([
  "paragraph",
  "heading",
  "blockquote",
  "bulletList",
  "orderedList",
  "codeBlock",
  "horizontalRule",
  "table",
  "image",
  "embed",
]);

/** How link marks, images and videos are read: from the stored forms, or from resolved ones. */
export interface Readers {
  /** The attributes of a link mark that stays, or undefined. */
  link(attrs: unknown): JsonObject | undefined;
  /** The asset of an image node that stays, or undefined. */
  image(attrs: unknown): unknown;
  /** The video of an embed node that stays, or undefined. */
  embed(attrs: unknown): unknown;
}

function allows(parent: string, child: string): boolean {
  switch (parent) {
    case "doc":
    case "blockquote":
    case "listItem":
    case "tableHeader":
    case "tableCell":
      return BLOCK_CHILDREN.has(child);
    case "paragraph":
    case "heading":
      return child === "text" || child === "hardBreak" || child === "image";
    case "bulletList":
    case "orderedList":
      return child === "listItem";
    case "table":
      return child === "tableRow";
    case "tableRow":
      return child === "tableHeader" || child === "tableCell";
    case "codeBlock":
      return child === "text";
    default:
      return false;
  }
}

/** A number without a fraction, as an integer. */
function integer(value: unknown): number | undefined {
  return typeof value === "number" && Number.isInteger(value) ? value : undefined;
}

function span(value: unknown): number {
  const n = integer(value);
  return n !== undefined && n >= 1 && n <= 1000 ? n : 1;
}

const LANGUAGE = /^[a-z0-9+#-]{1,32}$/;

function coercedAttrs(type: string, stored: unknown): JsonObject | undefined {
  const member = (key: string) => own(stored, key);
  switch (type) {
    case "heading": {
      const level = integer(member("level"));
      return { level: level === undefined ? 2 : Math.min(Math.max(level, 1), 6) };
    }
    case "orderedList": {
      const start = integer(member("start"));
      return { start: start !== undefined && start >= 1 ? start : 1 };
    }
    case "tableHeader":
    case "tableCell":
      return { colspan: span(member("colspan")), rowspan: span(member("rowspan")) };
    case "codeBlock": {
      const language = string(member("language"));
      return { language: language !== undefined && LANGUAGE.test(language) ? language : null };
    }
    default:
      return undefined;
  }
}

function newNode(members: JsonObject, content: JsonObject[] | undefined, marks: JsonObject[]) {
  const node: JsonObject = { ...members };
  if (content !== undefined && content.length > 0) node["content"] = content;
  if (marks.length > 0) node["marks"] = marks;
  return node;
}

function mergeTexts(nodes: JsonObject[]): JsonObject[] {
  const merged: JsonObject[] = [];
  for (const node of nodes) {
    const last = merged[merged.length - 1];
    if (
      last !== undefined &&
      last["type"] === "text" &&
      node["type"] === "text" &&
      deepEqual(last["marks"], node["marks"])
    ) {
      merged[merged.length - 1] = {
        ...last,
        text: `${last["text"] as string}${node["text"] as string}`,
      };
      continue;
    }
    merged.push(node);
  }
  return merged;
}

class Normalizer {
  constructor(private readonly readers: Readers) {}

  children(parent: string, content: unknown, depth: number): JsonObject[] {
    const placed: JsonObject[] = [];
    if (Array.isArray(content)) {
      for (const node of content) this.place(parent, node, depth, placed);
    }
    return parent === "paragraph" || parent === "heading" || parent === "codeBlock"
      ? mergeTexts(placed)
      : placed;
  }

  private place(parent: string, node: unknown, depth: number, placed: JsonObject[]): void {
    if (depth > RICH_TEXT_MAX_DEPTH || !isObject(node)) return;
    const type = string(own(node, "type")) ?? "";
    const known = type === "text" || NODE_TYPES.has(type);
    if (!known || !allows(parent, type)) {
      if (type === "text") return;
      const content = own(node, "content");
      if (Array.isArray(content)) {
        for (const child of content) this.place(parent, child, depth + 1, placed);
      }
      return;
    }
    const inline = parent === "paragraph" || parent === "heading";
    switch (type) {
      case "text": {
        const text = string(own(node, "text"));
        if (text === undefined || text === "") return;
        const marks = parent === "codeBlock" ? [] : this.marks(own(node, "marks"));
        placed.push(newNode({ type: "text", text }, undefined, marks));
        return;
      }
      case "hardBreak":
        placed.push(newNode({ type: "hardBreak" }, undefined, this.marks(own(node, "marks"))));
        return;
      case "image": {
        const asset = this.readers.image(own(node, "attrs"));
        if (asset === undefined) return;
        const marks = inline ? this.marks(own(node, "marks")) : [];
        placed.push(newNode({ type: "image", attrs: { asset } }, undefined, marks));
        return;
      }
      case "embed": {
        const embed = this.readers.embed(own(node, "attrs"));
        if (embed !== undefined) placed.push({ type: "embed", attrs: { embed } });
        return;
      }
      case "horizontalRule":
        placed.push({ type: "horizontalRule" });
        return;
      default: {
        const members: JsonObject = { type };
        const attrs = coercedAttrs(type, own(node, "attrs"));
        if (attrs !== undefined) members["attrs"] = attrs;
        const children = this.children(type, own(node, "content"), depth + 1);
        placed.push(newNode(members, children, []));
      }
    }
  }

  /** The known marks in stored order, each type once, links read by the readers. */
  private marks(stored: unknown): JsonObject[] {
    const seen = new Set<string>();
    const marks: JsonObject[] = [];
    if (!Array.isArray(stored)) return marks;
    for (const mark of stored) {
      const type = string(own(mark, "type"));
      if (type === undefined || !MARK_TYPES.has(type) || seen.has(type)) continue;
      seen.add(type);
      if (type === "link") {
        const attrs = this.readers.link(own(mark, "attrs"));
        if (attrs !== undefined) marks.push({ type: "link", attrs });
      } else {
        marks.push({ type });
      }
    }
    return marks;
  }
}

/**
 * The document of a rich text value with known nodes, marks and attributes only, or undefined
 * for a value that is not an object of type `doc`.
 */
export function normalizeDoc(value: unknown, readers: Readers): JsonObject | undefined {
  if (!isObject(value) || own(value, "type") !== "doc") return undefined;
  const content = new Normalizer(readers).children("doc", own(value, "content"), 1);
  const doc: JsonObject = { type: "doc" };
  if (content.length > 0) doc["content"] = content;
  return doc;
}

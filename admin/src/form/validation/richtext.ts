// The rules of a rich text value on write, in the browser: its structure against the node table and
// the field's profile, and the values of its link marks.

import {
  hasControlCharacter,
  identifier,
  integer,
  trimBlank,
  validEmail,
  validPhone,
  validUrl,
} from "./rules";

/** The profile of a rich text field, from its options in the schema description. */
export interface RichTextProfile {
  nodes: readonly string[];
  marks: readonly string[];
  heading_levels: readonly number[];
  link_types: readonly string[];
}

/** A structural problem (`validation.richText` with its reason and pointer) or a rule's key. */
export type RichTextViolation =
  { kind: "structure"; reason: string; at: string } | { kind: "rule"; key: string };

type Group = "block" | "inline" | "none";
type Content =
  "document" | "inline" | "listItems" | "paragraphThenBlocks" | "blocks" | "texts" | "nothing";

const NODES: Readonly<Record<string, { group: Group; content: Content }>> = {
  doc: { group: "none", content: "document" },
  paragraph: { group: "block", content: "inline" },
  heading: { group: "block", content: "inline" },
  bulletList: { group: "block", content: "listItems" },
  orderedList: { group: "block", content: "listItems" },
  listItem: { group: "none", content: "paragraphThenBlocks" },
  blockquote: { group: "block", content: "blocks" },
  codeBlock: { group: "block", content: "texts" },
  horizontalRule: { group: "block", content: "nothing" },
  image: { group: "block", content: "nothing" },
  hardBreak: { group: "inline", content: "nothing" },
  text: { group: "inline", content: "nothing" },
};

const MARKS = ["link", "bold", "italic", "underline", "strike", "code"] as const;

export const CODE_LANGUAGE = /^[a-z0-9-]{1,32}$/;

const MAX_DEPTH = 32;
const MAX_LIST_START = 99_999;

type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function typeOf(value: unknown): string | null {
  if (!isObject(value)) return null;
  const type = value["type"];
  return typeof type === "string" && type in NODES ? type : null;
}

function structure(reason: string, at: string): RichTextViolation {
  return { kind: "structure", reason, at };
}

/** `content` or `marks`: missing is empty; anything but an array is `null`. */
function array(object: Json, name: string): readonly unknown[] | null {
  const value = object[name];
  if (value === undefined) return [];
  return Array.isArray(value) ? (value as readonly unknown[]) : null;
}

function isEmptyText(node: unknown): boolean {
  return isObject(node) && node["type"] === "text" && node["text"] === "";
}

/** The link of a `link` mark's attributes, as a link field reads it without `text`. */
type MarkLink =
  | { type: "page"; leaf: string }
  | { type: "url"; url: string }
  | { type: "email"; email: string }
  | { type: "phone"; phone: string };

function markLink(mark: Json): MarkLink | null {
  const attrs = mark["attrs"];
  if (!isObject(attrs)) return null;
  const type = attrs["type"];
  if (type === "url" && attrs["new_tab"] !== undefined && typeof attrs["new_tab"] !== "boolean") {
    return null;
  }
  const target = (member: string): string | null => {
    const value = attrs[member];
    if (typeof value !== "string") return null;
    const trimmed = trimBlank(value);
    return trimmed === "" ? null : trimmed;
  };
  switch (type) {
    case "page": {
      const leaf = identifier(attrs["leaf"]);
      return leaf === null ? null : { type, leaf };
    }
    case "url": {
      const url = target("url");
      return url === null ? null : { type, url };
    }
    case "email": {
      const email = target("email");
      return email === null ? null : { type, email };
    }
    case "phone": {
      const phone = target("phone");
      return phone === null ? null : { type, phone };
    }
    default:
      return null;
  }
}

/** The key of the rule a link's target breaks, if any. */
export function linkTargetProblem(
  link: { type: string; url?: string; email?: string; phone?: string },
  schemes: readonly string[],
): string | null {
  switch (link.type) {
    case "url":
      return validUrl(link.url ?? "", schemes) ? null : "validation.url";
    case "email":
      return validEmail(link.email ?? "") ? null : "validation.email";
    case "phone":
      return validPhone(link.phone ?? "") ? null : "validation.phone";
    default:
      return null;
  }
}

function allowedNode(type: string, profile: RichTextProfile): boolean {
  return type === "doc" || type === "paragraph" || type === "text" || profile.nodes.includes(type);
}

/**
 * The first violation of a rich text value in document order, or `null` when it passes. `value` is
 * an object (the caller handles `null` and other JSON types).
 */
export function richTextViolation(
  value: Json,
  profile: RichTextProfile,
  schemes: readonly string[],
): RichTextViolation | null {
  if (typeOf(value) !== "doc") return structure("not_a_document", "");

  const attributes = (type: string, object: Json, at: string): RichTextViolation | null => {
    const raw = object["attrs"];
    const withAttrs =
      type === "heading" || type === "orderedList" || type === "codeBlock" || type === "image";
    if (raw !== undefined && !isObject(raw))
      return withAttrs ? structure("invalid_attr", at) : null;
    const attrs = isObject(raw) ? raw : {};
    let valid = true;
    if (type === "heading") {
      const level = integer(attrs["level"]);
      valid = level !== null && profile.heading_levels.includes(level);
    } else if (type === "orderedList") {
      const start = attrs["start"];
      valid =
        start === undefined || ((n) => n !== null && n >= 1 && n <= MAX_LIST_START)(integer(start));
    } else if (type === "codeBlock") {
      const language = attrs["language"];
      valid =
        language === undefined ||
        language === null ||
        (typeof language === "string" && CODE_LANGUAGE.test(language));
    } else if (type === "image") {
      valid = identifier(attrs["asset"]) !== null;
    }
    return valid ? null : structure("invalid_attr", at);
  };

  const marksOf = (
    marks: readonly unknown[],
    inCodeBlock: boolean,
    at: string,
  ): RichTextViolation | null => {
    const types: string[] = [];
    for (const mark of marks) {
      const type = isObject(mark) ? mark["type"] : undefined;
      if (typeof type !== "string" || !(MARKS as readonly string[]).includes(type)) {
        return structure("unknown_mark", at);
      }
      if (!profile.marks.includes(type)) return structure("mark_not_allowed", at);
      if (type === "link") {
        const link = markLink(mark as Json);
        if (link === null) return structure("invalid_attr", at);
        if (!profile.link_types.includes(link.type))
          return { kind: "rule", key: "validation.linkType" };
        const key = linkTargetProblem(link, schemes);
        if (key !== null) return { kind: "rule", key };
      }
      if (!types.includes(type)) types.push(type);
    }
    if ((types.includes("code") && types.length > 1) || (inCodeBlock && types.length > 0)) {
      return structure("invalid_marks", at);
    }
    return null;
  };

  const content = (
    type: string,
    children: readonly unknown[],
    at: string,
  ): RichTextViolation | null => {
    const kept: [number, string][] = [];
    children.forEach((child, index) => {
      if (isEmptyText(child)) return;
      const childType = typeOf(child);
      if (childType !== null) kept.push([index, childType]);
    });
    const misfit = (index: number) =>
      structure("invalid_content", `${at}/content/${String(index)}`);
    const first = (fits: (child: string) => boolean): number | null =>
      kept.find(([, child]) => !fits(child))?.[0] ?? null;
    const isBlock = (child: string) => NODES[child]?.group === "block";
    let needsOne = false;
    let bad: number | null = null;
    switch (NODES[type]?.content) {
      case "document":
        bad = first(isBlock);
        break;
      case "blocks":
        bad = first(isBlock);
        needsOne = true;
        break;
      case "inline":
        bad = first((child) => NODES[child]?.group === "inline");
        break;
      case "listItems":
        bad = first((child) => child === "listItem");
        needsOne = true;
        break;
      case "paragraphThenBlocks": {
        const head = kept[0];
        if (head !== undefined && head[1] !== "paragraph") bad = head[0];
        else bad = kept.slice(1).find(([, child]) => !isBlock(child))?.[0] ?? null;
        needsOne = true;
        break;
      }
      case "texts":
        bad = first((child) => child === "text");
        break;
      default:
        bad = kept[0]?.[0] ?? null;
    }
    if (bad !== null) return misfit(bad);
    if (needsOne && kept.length === 0) return structure("invalid_content", at);
    return null;
  };

  const node = (
    raw: unknown,
    at: string,
    level: number,
    parent: string | null,
  ): RichTextViolation | null => {
    if (!isObject(raw)) return structure("invalid_content", at);
    const type = typeOf(raw);
    if (type === null) return structure("unknown_node", at);
    if (!allowedNode(type, profile)) return structure("node_not_allowed", at);
    const children = array(raw, "content");
    if (children === null) return structure("invalid_content", at);
    const marks = type === "text" ? array(raw, "marks") : [];
    if (marks === null) return structure("invalid_content", at);
    const attrProblem = attributes(type, raw, at);
    if (attrProblem !== null) return attrProblem;
    if (type === "text") {
      const markProblem = marksOf(marks, parent === "codeBlock", at);
      if (markProblem !== null) return markProblem;
      const text = raw["text"];
      if (typeof text !== "string") return structure("invalid_text", at);
      if (hasControlCharacter(text)) return { kind: "rule", key: "validation.controlCharacter" };
    }
    if (level > MAX_DEPTH) return structure("too_deep", at);
    for (const [index, child] of children.entries()) {
      const problem = node(child, `${at}/content/${String(index)}`, level + 1, type);
      if (problem !== null) return problem;
    }
    return content(type, children, at);
  };

  return node(value, "", 0, null);
}

/** Whether a rich text value is empty: no text node with a non-blank character and no image. */
export function richTextIsEmpty(value: unknown): boolean {
  const visit = (node: unknown): boolean => {
    if (!isObject(node)) return true;
    if (node["type"] === "image") return false;
    if (
      node["type"] === "text" &&
      typeof node["text"] === "string" &&
      /[^\t\n\r ]/.test(node["text"])
    ) {
      return false;
    }
    const children = node["content"];
    return Array.isArray(children) ? children.every(visit) : true;
  };
  return visit(value);
}

/** The `page` link marks and `image` nodes of a rich text value: leaf and asset identifiers. */
export function richTextReferences(value: unknown): { leaves: string[]; assets: string[] } {
  const leaves: string[] = [];
  const assets: string[] = [];
  const visit = (node: unknown) => {
    if (!isObject(node)) return;
    if (node["type"] === "image" && isObject(node["attrs"])) {
      const asset = identifier(node["attrs"]["asset"]);
      if (asset !== null && !assets.includes(asset)) assets.push(asset);
    }
    const marks = node["marks"];
    if (Array.isArray(marks)) {
      for (const mark of marks) {
        if (isObject(mark) && mark["type"] === "link") {
          const link = markLink(mark);
          if (link?.type === "page" && !leaves.includes(link.leaf)) leaves.push(link.leaf);
        }
      }
    }
    const children = node["content"];
    if (Array.isArray(children)) for (const child of children) visit(child);
  };
  visit(value);
  return { leaves, assets };
}

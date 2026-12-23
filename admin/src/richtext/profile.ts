// A rich text field's profile as the admin reads it from the schema description, the toolbar
// controls it turns on, and whether a stored document holds content the profile does not allow.

import type { FieldDescription, SchemaDescription } from "../data/schema";
import type { RichTextProfile } from "../form/validation/richtext";

export type { RichTextProfile };

/** The canonical mark order, also when a description carries none. */
export const DEFAULT_MARK_ORDER: readonly string[] = [
  "link",
  "bold",
  "italic",
  "underline",
  "strike",
  "code",
];

/** The URL schemes a `url` link may use, also when a description carries none. */
export const DEFAULT_URL_SCHEMES: readonly string[] = ["http", "https"];

/** The nodes every profile allows. */
const ALWAYS: readonly string[] = ["doc", "paragraph", "text"];

function strings(value: unknown): string[] {
  return Array.isArray(value)
    ? (value as unknown[]).filter((item): item is string => typeof item === "string")
    : [];
}

/** The profile of a rich text field, from its options. */
export function profileOf(field: FieldDescription): RichTextProfile {
  const options = field.options;
  return {
    nodes: strings(options["nodes"]),
    marks: strings(options["marks"]),
    heading_levels: Array.isArray(options["heading_levels"])
      ? (options["heading_levels"] as unknown[]).filter(
          (level): level is number => typeof level === "number",
        )
      : [],
    link_types: strings(options["link_types"]),
  };
}

/** The mark order and URL schemes of the description. */
export function richTextCatalog(schema: SchemaDescription): {
  markOrder: readonly string[];
  schemes: readonly string[];
} {
  const catalog = schema.schema.rich_text;
  return {
    markOrder:
      catalog !== undefined && catalog.mark_order.length > 0
        ? catalog.mark_order
        : DEFAULT_MARK_ORDER,
    schemes:
      catalog !== undefined && catalog.url_schemes.length > 0
        ? catalog.url_schemes
        : DEFAULT_URL_SCHEMES,
  };
}

/** The node names of a profile: its nodes and the three every profile has. */
export function profileNodes(profile: RichTextProfile): string[] {
  return [...ALWAYS, ...profile.nodes];
}

/** The toolbar controls, in toolbar order. */
const MARKS = ["bold", "italic", "underline", "strike", "code"] as const;
const NODES = ["bulletList", "orderedList", "blockquote", "codeBlock", "horizontalRule"] as const;
const HEADINGS = ["heading1", "heading2", "heading3", "heading4", "heading5", "heading6"] as const;

export type ControlName =
  | (typeof MARKS)[number]
  | (typeof NODES)[number]
  | (typeof HEADINGS)[number]
  | "link"
  | "image"
  | "embed"
  | "hardBreak";

/** List items are created with their list. Every configurable feature has a control. */
export function controlsOf(profile: RichTextProfile): ControlName[] {
  const controls: ControlName[] = MARKS.filter((mark) => profile.marks.includes(mark));
  if (profile.nodes.includes("heading")) {
    for (const heading of HEADINGS) {
      if (profile.heading_levels.includes(Number(heading.at(-1)))) controls.push(heading);
    }
  }
  controls.push(...NODES.filter((node) => profile.nodes.includes(node)));
  if (profile.marks.includes("link")) controls.push("link");
  if (profile.nodes.includes("image")) controls.push("image");
  if (profile.nodes.includes("embed")) controls.push("embed");
  if (profile.nodes.includes("hardBreak")) controls.push("hardBreak");
  return controls;
}

/**
 * Whether a stored document holds a node or mark type the profile does not list: the editor
 * cannot hold it, so the field shows the text read-only and keeps the value as it is.
 */
export function hasUnsupportedContent(value: unknown, profile: RichTextProfile): boolean {
  const nodes = new Set(profileNodes(profile));
  const marks = new Set(profile.marks);
  const visit = (node: unknown): boolean => {
    if (typeof node !== "object" || node === null || Array.isArray(node)) return false;
    const record = node as Record<string, unknown>;
    const type = record["type"];
    if (typeof type === "string" && !nodes.has(type)) return true;
    const nodeMarks = record["marks"];
    if (Array.isArray(nodeMarks)) {
      for (const mark of nodeMarks as unknown[]) {
        const name =
          typeof mark === "object" && mark !== null
            ? (mark as Record<string, unknown>)["type"]
            : undefined;
        if (typeof name === "string" && !marks.has(name)) return true;
      }
    }
    const content = record["content"];
    return Array.isArray(content) && (content as unknown[]).some(visit);
  };
  return visit(value);
}

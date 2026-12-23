import {
  toRichTextTree,
  type EmbedValue,
  type RichTextDoc,
  type RichTextMarkType,
  type RichTextNodeType,
  type RichTextTreeNode,
} from "@oxleaf/core";
import {
  createElement,
  useMemo,
  type ComponentType,
  type JSX,
  type ReactElement,
  type ReactNode,
} from "react";
import { OxleafEmbed, type OxleafEmbedProps } from "./embed.js";
import { useOxleafContext, type RichTextComponents } from "./provider.js";

type Nodes = NonNullable<RichTextComponents["nodes"]>;
type Marks = NonNullable<RichTextComponents["marks"]>;
type Mapped = ComponentType<{
  node?: RichTextTreeNode;
  mark?: RichTextTreeNode;
  children?: ReactNode;
}>;

const MARK_TAGS: Record<RichTextMarkType, string> = {
  bold: "strong",
  italic: "em",
  underline: "u",
  strike: "s",
  code: "code",
  link: "a",
};

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function count(value: unknown): number | undefined {
  return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {};
}

/** The `img` of a rich text image: the transform's fallback format, or the original. */
function imageProps(asset: unknown, transform: string | undefined): Record<string, unknown> {
  const fields = record(asset);
  const transforms = record(fields["transforms"]);
  const t =
    typeof transform === "string" && Object.hasOwn(transforms, transform)
      ? record(transforms[transform])
      : null;
  const sources = t !== null && Array.isArray(t["sources"]) ? (t["sources"] as unknown[]) : [];
  const fallback = sources.length > 0 ? record(sources[sources.length - 1])["srcset"] : undefined;
  const alt = text(fields["alt"]);
  // An empty `src` is left out rather than rendered: React refuses it.
  const src = (value: unknown) => text(value) || undefined;
  if (t !== null && typeof fallback === "string") {
    return {
      src: src(t["src"]),
      srcSet: fallback,
      width: count(t["width"]),
      height: count(t["height"]),
      alt,
      loading: "lazy",
    };
  }
  return {
    src: src(fields["url"]),
    width: count(fields["width"]),
    height: count(fields["height"]),
    alt,
    loading: "lazy",
  };
}

function nodeElement(
  node: Extract<RichTextTreeNode, { kind: "node" }>,
  children: ReactNode[],
  imageTransform: string | undefined,
): ReactElement {
  const key = node.key;
  const attrs = node.attrs;
  switch (node.type) {
    case "paragraph":
      return createElement("p", { key }, ...children);
    case "heading": {
      const level = count(attrs["level"]);
      const n = level !== undefined && level >= 1 && level <= 6 ? Math.trunc(level) : 2;
      return createElement(`h${n}`, { key }, ...children);
    }
    case "blockquote":
      return createElement("blockquote", { key }, ...children);
    case "bulletList":
      return createElement("ul", { key }, ...children);
    case "orderedList": {
      const start = count(attrs["start"]);
      return createElement(
        "ol",
        start !== undefined && start !== 1 ? { key, start } : { key },
        ...children,
      );
    }
    case "listItem":
      return createElement("li", { key }, ...children);
    case "codeBlock": {
      const language = attrs["language"];
      const code = typeof language === "string" ? { className: `language-${language}` } : null;
      return createElement("pre", { key }, createElement("code", code, ...children));
    }
    case "horizontalRule":
      return createElement("hr", { key });
    case "hardBreak":
      return createElement("br", { key });
    case "table":
      return createElement("table", { key }, createElement("tbody", null, ...children));
    case "tableRow":
      return createElement("tr", { key }, ...children);
    case "tableHeader":
    case "tableCell": {
      const props: Record<string, unknown> = { key };
      const colspan = count(attrs["colspan"]);
      const rowspan = count(attrs["rowspan"]);
      if (colspan !== undefined && colspan > 1) props["colSpan"] = colspan;
      if (rowspan !== undefined && rowspan > 1) props["rowSpan"] = rowspan;
      return createElement(node.type === "tableHeader" ? "th" : "td", props, ...children);
    }
    case "image":
      return createElement("img", { key, ...imageProps(attrs["asset"], imageTransform) });
    case "embed": {
      const embed = attrs["embed"] as EmbedValue;
      const player: OxleafEmbedProps = { embed };
      if (imageTransform !== undefined) player.transform = imageTransform;
      const caption = text(embed.caption);
      if (caption === "") return createElement(OxleafEmbed, { key, ...player });
      return createElement(
        "figure",
        { key },
        createElement(OxleafEmbed, player),
        createElement("figcaption", null, caption),
      );
    }
  }
}

function markElement(
  mark: Extract<RichTextTreeNode, { kind: "mark" }>,
  children: ReactNode[],
): ReactElement {
  if (mark.type === "link") {
    const href = text(mark.attrs["href"]);
    const newTab = mark.attrs["new_tab"] === true;
    const props = newTab
      ? { key: mark.key, href, target: "_blank", rel: "noopener noreferrer" }
      : { key: mark.key, href };
    return createElement("a", props, ...children);
  }
  return createElement(MARK_TAGS[mark.type], { key: mark.key }, ...children);
}

function own<T>(map: Partial<Record<string, T>> | undefined, key: string): T | undefined {
  return map !== undefined && Object.hasOwn(map, key) ? map[key] : undefined;
}

function render(
  tree: RichTextTreeNode[],
  nodes: Nodes[],
  marks: Marks[],
  imageTransform: string | undefined,
): ReactNode[] {
  return tree.map((item): ReactNode => {
    if (item.kind === "text") return item.text;
    const children = render(item.children, nodes, marks, imageTransform);
    const maps: Partial<Record<string, unknown>>[] = item.kind === "node" ? nodes : marks;
    const component = maps
      .map((map) => own(map, item.type) as Mapped | undefined)
      .find((found) => found !== undefined);
    if (component !== undefined) {
      const prop = item.kind === "node" ? { node: item } : { mark: item };
      return createElement(component, { key: item.key, ...prop }, ...children);
    }
    return item.kind === "mark"
      ? markElement(item, children)
      : nodeElement(item, children, imageTransform);
  });
}

/** The props of `RichText`. */
export interface RichTextProps extends RichTextComponents {
  doc: RichTextDoc | null | undefined;
  /** The wrapper element; `div` by default. */
  as?: keyof JSX.IntrinsicElements;
  className?: string;
  /** The transform of the images, when the asset has it. */
  imageTransform?: string;
  /** The field handle the wrapper carries as `data-oxleaf-field`. */
  field?: string;
}

/**
 * Renders a rich text document inside `as`, from a fixed map of elements, with `className` and
 * with `data-oxleaf-field` when `field` is given. `nodes` and `marks`, then the provider's maps,
 * name components that render a node or mark type instead: they get the prop `node` or `mark` and
 * the children. Images and the posters of videos use the transform `imageTransform` when the asset
 * has it; a video is the player of `OxleafEmbed`.
 */
export function RichText({
  doc,
  as = "div",
  className,
  nodes,
  marks,
  imageTransform,
  field,
}: RichTextProps): JSX.Element {
  const context = useOxleafContext();
  const tree = useMemo(() => toRichTextTree(doc), [doc]);
  const children = render(
    tree,
    [nodes ?? {}, context?.nodes ?? {}],
    [marks ?? {}, context?.marks ?? {}],
    imageTransform,
  );
  const props: Record<string, unknown> = {};
  if (className !== undefined) props["className"] = className;
  if (field !== undefined) props["data-oxleaf-field"] = field;
  return createElement(as, props, ...children);
}

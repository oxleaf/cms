import {
  toRichTextTree,
  type EmbedValue,
  type RichTextDoc,
  type RichTextMarkType,
  type RichTextNodeType,
  type RichTextTreeNode,
} from "@oxleaf/core";
import {
  Text,
  computed,
  createVNode,
  defineComponent,
  h,
  toRaw,
  type Component,
  type PropType,
  type VNode,
  type VNodeChild,
} from "vue";
import { OxleafEmbed } from "./embed.js";
import { oxleafContext } from "./plugin.js";

type Nodes = Partial<Record<RichTextNodeType, Component>>;
type Marks = Partial<Record<RichTextMarkType, Component>>;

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
function imageAttrs(asset: unknown, transform: string | undefined): Record<string, unknown> {
  const fields = record(asset);
  const transforms = record(fields["transforms"]);
  const t =
    typeof transform === "string" && Object.hasOwn(transforms, transform)
      ? record(transforms[transform])
      : null;
  const sources = t !== null && Array.isArray(t["sources"]) ? (t["sources"] as unknown[]) : [];
  const fallback = sources.length > 0 ? record(sources[sources.length - 1])["srcset"] : undefined;
  const alt = text(fields["alt"]);
  if (t !== null && typeof fallback === "string") {
    return {
      src: text(t["src"]),
      srcset: fallback,
      width: count(t["width"]),
      height: count(t["height"]),
      alt,
      loading: "lazy",
    };
  }
  return {
    src: text(fields["url"]),
    width: count(fields["width"]),
    height: count(fields["height"]),
    alt,
    loading: "lazy",
  };
}

function nodeElement(
  node: Extract<RichTextTreeNode, { kind: "node" }>,
  children: VNode[],
  imageTransform: string | undefined,
): VNode {
  const key = node.key;
  const attrs = node.attrs;
  switch (node.type) {
    case "paragraph":
      return h("p", { key }, children);
    case "heading": {
      const level = count(attrs["level"]);
      const n = level !== undefined && level >= 1 && level <= 6 ? Math.trunc(level) : 2;
      return h(`h${n}`, { key }, children);
    }
    case "blockquote":
      return h("blockquote", { key }, children);
    case "bulletList":
      return h("ul", { key }, children);
    case "orderedList": {
      const start = count(attrs["start"]);
      return h("ol", start !== undefined && start !== 1 ? { key, start } : { key }, children);
    }
    case "listItem":
      return h("li", { key }, children);
    case "codeBlock": {
      const language = attrs["language"];
      const code = typeof language === "string" ? { class: `language-${language}` } : null;
      return h("pre", { key }, [h("code", code, children)]);
    }
    case "horizontalRule":
      return h("hr", { key });
    case "hardBreak":
      return h("br", { key });
    case "table":
      return h("table", { key }, [h("tbody", children)]);
    case "tableRow":
      return h("tr", { key }, children);
    case "tableHeader":
    case "tableCell": {
      const props: Record<string, unknown> = { key };
      const colspan = count(attrs["colspan"]);
      const rowspan = count(attrs["rowspan"]);
      if (colspan !== undefined && colspan > 1) props["colspan"] = colspan;
      if (rowspan !== undefined && rowspan > 1) props["rowspan"] = rowspan;
      return h(node.type === "tableHeader" ? "th" : "td", props, children);
    }
    case "image":
      return h("img", { key, ...imageAttrs(attrs["asset"], imageTransform) });
    case "embed": {
      const embed = attrs["embed"] as EmbedValue;
      const player = { embed, transform: imageTransform };
      const caption = text(embed.caption);
      if (caption === "") return h(OxleafEmbed, { key, ...player });
      return h("figure", { key }, [h(OxleafEmbed, player), h("figcaption", caption)]);
    }
  }
}

function markElement(mark: Extract<RichTextTreeNode, { kind: "mark" }>, children: VNode[]): VNode {
  if (mark.type === "link") {
    const href = text(mark.attrs["href"]);
    const newTab = mark.attrs["new_tab"] === true;
    const props = newTab
      ? { key: mark.key, href, target: "_blank", rel: "noopener noreferrer" }
      : { key: mark.key, href };
    return h("a", props, children);
  }
  return h(MARK_TAGS[mark.type], { key: mark.key }, children);
}

function own<T>(map: Partial<Record<string, T>> | undefined, key: string): T | undefined {
  return map !== undefined && Object.hasOwn(map, key) ? map[key] : undefined;
}

function render(
  tree: RichTextTreeNode[],
  nodes: Nodes[],
  marks: Marks[],
  imageTransform: string | undefined,
): VNode[] {
  return tree.flatMap((item): VNode[] => {
    if (item.kind === "text") return [createVNode(Text, { key: item.key }, item.text)];
    const children = render(item.children, nodes, marks, imageTransform);
    const maps: Partial<Record<string, Component>>[] = item.kind === "node" ? nodes : marks;
    const component = maps.map((map) => own(map, item.type)).find((found) => found !== undefined);
    if (component !== undefined) {
      const prop = item.kind === "node" ? { node: item } : { mark: item };
      return [h(component, { key: item.key, ...prop }, { default: () => children })];
    }
    return [
      item.kind === "mark"
        ? markElement(item, children)
        : nodeElement(item, children, imageTransform),
    ];
  });
}

/**
 * Renders a rich text document inside `tag`, from a fixed map of elements, with
 * `data-oxleaf-field` when `field` is given. `nodes` and `marks`, then the plugin's maps, name
 * components that render a node or mark type instead: they get the prop `node` or `mark` and the
 * children as their default slot. Images and the posters of videos use the transform
 * `imageTransform` when the asset has it; a video is the player of `OxleafEmbed`.
 */
export const RichText = defineComponent({
  name: "RichText",
  props: {
    doc: { type: null as unknown as PropType<RichTextDoc | null | undefined> },
    tag: { type: String, default: "div" },
    nodes: { type: Object as PropType<Nodes> },
    marks: { type: Object as PropType<Marks> },
    imageTransform: { type: String },
    field: { type: String },
  },
  setup(props) {
    const context = oxleafContext();
    const tree = computed(() => toRichTextTree(toRaw(props.doc)));
    return () => {
      const nodes = [props.nodes ?? {}, context?.nodes ?? {}];
      const marks = [props.marks ?? {}, context?.marks ?? {}];
      const children: VNodeChild = render(tree.value, nodes, marks, props.imageTransform);
      const attrs = props.field === undefined ? null : { "data-oxleaf-field": props.field };
      return h(props.tag, attrs, children);
    };
  },
});

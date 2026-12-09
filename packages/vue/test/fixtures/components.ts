// The block components and test components of the frontend fixtures, in their Vue form.

import { defineComponent, h, type PropType } from "vue";
import { OxleafBlocks, RichText, type Block, type RichTextTreeNode } from "@oxleaf/vue";

type AnyBlock = Block & Record<string, unknown>;

const blockProp = { block: { type: Object as PropType<AnyBlock>, required: true as const } };

export const Quote = defineComponent({
  name: "Quote",
  props: blockProp,
  setup: (props) => () => h("blockquote", String(props.block["quote"])),
});

export const TextBlock = defineComponent({
  name: "TextBlock",
  props: blockProp,
  setup: (props) => () => h("div", [h(RichText, { doc: props.block["body"] as never })]),
});

export const Columns = defineComponent({
  name: "Columns",
  props: blockProp,
  setup: (props) => () =>
    h("div", [h(OxleafBlocks, { blocks: props.block["columns"] as Block[] })]),
});

export const Column = defineComponent({
  name: "Column",
  props: blockProp,
  setup: (props) => () =>
    h("div", [h(OxleafBlocks, { blocks: props.block["content"] as Block[] })]),
});

export const blocks = { quote: Quote, text: TextBlock, columns: Columns, column: Column };

/** What `TestLink` and `TestImage` were given, in render order. */
export const received: { link: RichTextTreeNode[]; image: RichTextTreeNode[] } = {
  link: [],
  image: [],
};

export const TestLink = defineComponent({
  name: "TestLink",
  props: { mark: { type: Object as PropType<RichTextTreeNode>, required: true } },
  setup(props, { slots }) {
    return () => {
      received.link.push(props.mark);
      return h("span", { "data-test": "link" }, slots.default?.());
    };
  },
});

export const TestImage = defineComponent({
  name: "TestImage",
  props: { node: { type: Object as PropType<RichTextTreeNode>, required: true } },
  setup(props, { slots }) {
    return () => {
      received.image.push(props.node);
      return h("span", { "data-test": "image" }, slots.default?.());
    };
  },
});

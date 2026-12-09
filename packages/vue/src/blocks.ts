import { blockAttrs, type Block } from "@oxleaf/core";
import { defineComponent, h, type Component, type PropType, type VNode } from "vue";
import { oxleafContext } from "./plugin.js";

declare const process: { env: Record<string, string | undefined> };

function isProduction(): boolean {
  try {
    return process.env["NODE_ENV"] === "production";
  } catch {
    return false;
  }
}

const unbound = new Set<string>();

function isBlock(value: unknown): value is Block {
  if (typeof value !== "object" || value === null) return false;
  const block = value as { _uid?: unknown; _type?: unknown };
  return typeof block._uid === "string" && typeof block._type === "string";
}

function own<T>(map: Record<string, T> | undefined, key: string): T | undefined {
  return map !== undefined && Object.hasOwn(map, key) ? map[key] : undefined;
}

/**
 * Renders one component per block, in order, without a wrapper element. A block's component
 * comes from `components`, else from the plugin's `blocks`, else it is `fallback`; it gets the
 * prop `block`, and the attributes `data-oxleaf-uid` and `data-oxleaf-block` fall through to its
 * root element. A block without a component renders nothing and is reported once per type.
 */
export const OxleafBlocks = defineComponent({
  name: "OxleafBlocks",
  inheritAttrs: false,
  props: {
    blocks: { type: Array as PropType<readonly Block[] | null> },
    components: { type: Object as PropType<Record<string, Component>> },
    fallback: { type: [Object, Function] as PropType<Component> },
  },
  setup(props) {
    const context = oxleafContext();
    const warned = context?.warned ?? unbound;
    return () => {
      const children: VNode[] = [];
      for (const block of Array.isArray(props.blocks) ? props.blocks : []) {
        if (!isBlock(block)) continue;
        const component =
          own(props.components, block._type) ?? own(context?.blocks, block._type) ?? props.fallback;
        if (component === undefined) {
          if (!warned.has(block._type) && !isProduction()) {
            warned.add(block._type);
            console.warn(`@oxleaf/vue: no component for the block type "${block._type}"`);
          }
          continue;
        }
        children.push(h(component, { key: block._uid, block, ...blockAttrs(block) }));
      }
      return children;
    };
  },
});

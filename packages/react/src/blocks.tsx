import { blockAttrs, type Block } from "@oxleaf/core";
import type { ComponentType, JSX, ReactElement } from "react";
import { useOxleafContext, type BlockComponentProps } from "./provider.js";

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

type BlockComponent = ComponentType<BlockComponentProps<any>>;

/** The props of `OxleafBlocks`. */
export interface OxleafBlocksProps {
  blocks: readonly Block[] | null | undefined;
  components?: Record<string, BlockComponent>;
  fallback?: BlockComponent;
}

/**
 * Renders one component per block, in order, as a fragment. A block's component comes from
 * `components`, else from the provider's `blocks`, else it is `fallback`; it gets the props `block`
 * and `attrs`, and spreads `attrs` (`data-oxleaf-uid` and `data-oxleaf-block`) on its root element.
 * A block without a component renders nothing and is reported once per type.
 */
export function OxleafBlocks({ blocks, components, fallback }: OxleafBlocksProps): JSX.Element {
  const context = useOxleafContext();
  const warned = context?.warned ?? unbound;
  const children: ReactElement[] = [];
  for (const block of Array.isArray(blocks) ? (blocks as unknown[]) : []) {
    if (!isBlock(block)) continue;
    const Component = own(components, block._type) ?? own(context?.blocks, block._type) ?? fallback;
    if (Component === undefined) {
      if (!warned.has(block._type) && !isProduction()) {
        warned.add(block._type);
        console.warn(`@oxleaf/react: no component for the block type "${block._type}"`);
      }
      continue;
    }
    children.push(<Component key={block._uid} block={block} attrs={blockAttrs(block)} />);
  }
  return <>{children}</>;
}

// The block components and test components of the frontend fixtures, in their React form.

import type { ReactNode } from "react";
import {
  OxleafBlocks,
  RichText,
  type Block,
  type BlockComponentProps,
  type RichTextDoc,
  type RichTextTreeNode,
} from "@oxleaf/react";

type AnyBlock = BlockComponentProps<any>["block"] & Record<string, unknown>;
type Props = { block: AnyBlock; attrs: BlockComponentProps["attrs"] };

export function Quote({ block, attrs }: Props) {
  return <blockquote {...attrs}>{String(block["quote"])}</blockquote>;
}

export function TextBlock({ block, attrs }: Props) {
  return (
    <div {...attrs}>
      <RichText doc={block["body"] as RichTextDoc | null} />
    </div>
  );
}

export function Columns({ block, attrs }: Props) {
  return (
    <div {...attrs}>
      <OxleafBlocks blocks={block["columns"] as Block[]} />
    </div>
  );
}

export function Column({ block, attrs }: Props) {
  return (
    <div {...attrs}>
      <OxleafBlocks blocks={block["content"] as Block[]} />
    </div>
  );
}

export const blocks = { quote: Quote, text: TextBlock, columns: Columns, column: Column };

/** What `TestLink` and `TestImage` were given, in render order. */
export const received: { link: RichTextTreeNode[]; image: RichTextTreeNode[] } = {
  link: [],
  image: [],
};

export function TestLink({ mark, children }: { mark: RichTextTreeNode; children?: ReactNode }) {
  received.link.push(mark);
  return <span data-test="link">{children}</span>;
}

export function TestImage({ node, children }: { node: RichTextTreeNode; children?: ReactNode }) {
  received.image.push(node);
  return <span data-test="image">{children}</span>;
}

// The fields of the fixture's content types and blocks that the pages read, as leaf props carry
// them.
import type { AssetRef, Block, BlockAttrs, LeafRef, LinkValue, RichTextDoc } from "@oxleaf/core";

/** The props of a block component, with the block's own fields. */
export interface BlockProps<Fields> {
  block: Fields & { _uid: string; _type: string };
  attrs: BlockAttrs;
}

export interface HeroBlock {
  heading: string;
  subheading: string;
  image: AssetRef | null;
}

export interface TextBlock {
  body: RichTextDoc | null;
}

export interface ImageBlock {
  image: AssetRef | null;
  caption: string;
}

export interface GalleryBlock {
  images: AssetRef[];
}

export interface ColumnsBlock {
  columns: Block[];
}

export interface ColumnBlock {
  content: Block[];
}

export interface QuoteBlock {
  quote: string;
  author: string;
}

export interface CtaBlock {
  label: string;
  link: LinkValue | null;
}

export interface PageFields {
  title: string;
  blocks: Block[];
}

export interface ArticleFields {
  title: string;
  summary: string;
  category: LeafRef | null;
  body: RichTextDoc | null;
}

export interface CategoryFields {
  title: string;
  description: string;
}

export interface MenuFields {
  items: { _uid: string; label: string; link: LinkValue | null }[];
}

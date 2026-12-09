// The `Register` augmentation the tests type-check against.

import type { Block, BlockOf, LeafRef, LinkValue, RichTextDoc } from "@oxleaf/core";

export interface PageFields {
  title: string;
  blocks: Block[];
}

export interface ArticleFields {
  title: string;
  summary: string | null;
  category: LeafRef<"category"> | null;
  body: RichTextDoc | null;
}

export interface CategoryFields {
  title: string;
}

export interface MenuFields {
  items: { _uid: string; label: string; link: LinkValue | null }[];
}

export interface QuoteBlock {
  quote: string;
  author: string | null;
}

export interface TextBlock {
  body: RichTextDoc | null;
}

export interface ColumnsBlock {
  columns: BlockOf<"column">[];
}

export interface ColumnBlock {
  content: Block[];
}

declare module "@oxleaf/core" {
  interface Register {
    contentTypes: {
      page: PageFields;
      article: ArticleFields;
      category: CategoryFields;
      menu: MenuFields;
    };
    blocks: { quote: QuoteBlock; text: TextBlock; columns: ColumnsBlock; column: ColumnBlock };
    sites: "demo-en" | "demo-nl";
    transforms: "card";
  }
}

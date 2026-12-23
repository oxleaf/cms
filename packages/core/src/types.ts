/**
 * Augmented by the file that `oxleaf:types` generates. Without an augmentation every handle type
 * is `string` and every fields type is `Record<string, unknown>`.
 */
export interface Register {}

type Registered<K extends string, Fallback> = Register extends Record<K, infer V> ? V : Fallback;

/** The fields of every content type, by content type handle. */
export type ContentTypes = Registered<"contentTypes", Record<string, Record<string, unknown>>>;
/** The fields of every block type, by block handle. */
export type Blocks = Registered<"blocks", Record<string, Record<string, unknown>>>;
export type ContentTypeHandle = keyof ContentTypes & string;
export type BlockHandle = keyof Blocks & string;
export type SiteHandle = Registered<"sites", string>;
export type TransformHandle = Registered<"transforms", string>;

/** One block of a blocks field: its identifier, its type and its fields. */
export type BlockOf<H extends BlockHandle> = { _uid: string; _type: H } & Blocks[H];
/** A block of any type. */
export type Block = { [H in BlockHandle]: BlockOf<H> }[BlockHandle];

/** The leaf a page shows. */
export interface LeafMeta<H extends ContentTypeHandle = ContentTypeHandle> {
  id: string;
  content_type: H;
  /** The title of the variant that is rendered; "" when empty. */
  title: string;
  slug: string;
  /** The path within the site. */
  path: string;
  /** The link a page on the same origin carries; null for a non-routable leaf. */
  href: string | null;
  /** The absolute URL; null for a non-routable leaf. */
  url: string | null;
  /** When the live version was published; null without a live version. */
  published_at: string | null;
  /** The links to the leaf's routes without captures, by route name; absent when there are none. */
  routes?: Record<string, string>;
  /** Site-specific route patterns with captures, keyed by route name. */
  route_patterns?: Record<string, string>;
}

/** The route that answers a request: absent for a page's own URL. */
export interface RouteProps {
  name: string;
  /** The captured parameters: numbers for `int` captures, strings for slugs. */
  params: Record<string, string | number>;
  /** The path within the site. */
  path: string;
  /** The link a page on the same origin carries. */
  href: string;
  /** The absolute URL. */
  url: string;
}

/** One leaf's data without the page members: a layout leaf. */
export interface LeafData<H extends ContentTypeHandle = ContentTypeHandle> {
  leaf: LeafMeta<H>;
  fields: ContentTypes[H];
}

/** The site of the request. */
export interface SiteProps {
  handle: SiteHandle;
  name: string;
  locale: string;
  /** The site group handle. */
  group: string;
  /** The absolute URL of the site's root: origin, prefix and "/". */
  url: string;
}

/** One site on which the page's leaf answers its path. */
export interface Alternate {
  site: SiteHandle;
  name: string;
  locale: string;
  url: string;
  current: boolean;
}

/** The image a page shares on social networks. */
export interface OgImage {
  url: string;
  width: number | null;
  height: number | null;
  alt: string;
}

/** The SEO values of a page. */
export interface SeoProps {
  title: string;
  description: string | null;
  canonical: string | null;
  robots: string | null;
  og_image: OgImage | null;
}

/** The props of a page: what `useLeaf()` returns. */
export interface LeafProps<H extends ContentTypeHandle = ContentTypeHandle> extends LeafData<H> {
  site: SiteProps;
  alternates: Alternate[];
  ancestors: LeafRef[];
  seo: SeoProps;
  layout: Record<string, LeafData | null>;
  data: Record<string, unknown>;
  preview: PreviewInfo | null;
  /** The route that answers the request; absent for the page's own URL. */
  route?: RouteProps;
}

/** The props of the not-found page. */
export interface NotFoundProps {
  site: SiteProps;
  layout: Record<string, LeafData | null>;
}

/** A referenced leaf. */
export interface LeafRef<H extends ContentTypeHandle = ContentTypeHandle> {
  id: string;
  content_type: H;
  title: string;
  /** Null for a non-routable leaf. */
  href: string | null;
  /** Null for a reference inside the fields of a referenced leaf. */
  fields: RefFields<H> | null;
}

/**
 * A leaf that a relation declared `full` refers to: all its own fields, the blocks and rich text
 * ones included. Its own relations carry no fields.
 */
export interface FullLeafRef<H extends ContentTypeHandle = ContentTypeHandle> {
  id: string;
  content_type: H;
  title: string;
  /** Null for a non-routable leaf. */
  href: string | null;
  /** Null for a reference inside the fields of a referenced leaf. */
  fields: ContentTypes[H] | null;
}

/** The fields of a referenced leaf: its own fields without the blocks and rich text ones. */
export type RefFields<H extends ContentTypeHandle> = {
  [
    K in keyof ContentTypes[H] as NonNullable<ContentTypes[H][K]> extends
      RichTextDoc | readonly { _type: string }[]
      ? never
      : K
  ]: ContentTypes[H][K];
};

/** A resolved asset. */
export interface AssetRef {
  id: string;
  kind: "image" | "document" | "video" | "other";
  filename: string;
  media_type: string;
  /** Bytes. */
  size: number;
  /** The public URL of the original file. */
  url: string;
  /** The intrinsic size; null when the asset is not an image. */
  width: number | null;
  height: number | null;
  /** For the current site; "" when empty. */
  alt: string;
  /** For the current site; "" when empty. */
  title: string;
  /** The same on every site; "" when empty. */
  credit: string;
  /** In percent. */
  focal_point: { x: number; y: number } | null;
  /** By transform handle; {} when the asset is not an image. */
  transforms: Record<string, TransformRef>;
}

/** One named transform of an image. */
export interface TransformRef {
  /** The fallback URL: the smallest size in the fallback format. */
  src: string;
  /** The intrinsic size of `src`. */
  width: number;
  height: number;
  /**
   * One entry per format, best first; the last entry is the fallback format. `srcset` is a
   * ready-made attribute value, never empty.
   */
  sources: { type: string; srcset: string }[];
}

/** File information for a download link to the original asset. */
export type LinkedAsset = Pick<AssetRef, "id" | "filename" | "media_type" | "size" | "title">;

/** The value of an embed field: a video at a provider, with its poster resolved for the site. */
export interface EmbedValue {
  provider: "youtube" | "vimeo";
  id: string;
  /** The canonical URL of the video. */
  url: string;
  /** The start time in seconds. */
  start: number | null;
  /** Vimeo's hash of an unlisted video. */
  hash: string | null;
  /** The player's accessible name and its play button's label. */
  title: string;
  caption: string | null;
  /** `width/height`, such as `16/9`. */
  aspect_ratio: string;
  /** The length in seconds, when known. */
  duration: number | null;
  poster: AssetRef | null;
  status: "ok" | "pending" | "unavailable";
}

/** The value of a link field. */
export type LinkValue =
  | {
      type: "page";
      href: string;
      text: string | null;
      new_tab: boolean;
      leaf: { id: string; content_type: string; title: string };
    }
  | { type: "asset"; href: string; text: string | null; new_tab: boolean; asset: LinkedAsset }
  | { type: "url"; href: string; text: string | null; new_tab: boolean }
  | { type: "email"; href: string; text: string | null; new_tab: false; email: string }
  | { type: "phone"; href: string; text: string | null; new_tab: false; phone: string };

/** A resolved rich text document: the ProseMirror shape with Tiptap's node and mark names. */
export interface RichTextDoc {
  type: "doc";
  content?: RichTextBlock[];
}

export type RichTextBlock =
  | { type: "paragraph"; content?: RichTextInline[] }
  | { type: "heading"; attrs: { level: 1 | 2 | 3 | 4 | 5 | 6 }; content?: RichTextInline[] }
  | { type: "blockquote"; content?: RichTextBlock[] }
  | { type: "bulletList"; content?: RichTextListItem[] }
  | { type: "orderedList"; attrs: { start: number }; content?: RichTextListItem[] }
  | { type: "codeBlock"; attrs: { language: string | null }; content?: RichTextText[] }
  | { type: "horizontalRule" }
  | { type: "table"; content?: RichTextTableRow[] }
  | RichTextImage
  | RichTextEmbed;

export interface RichTextListItem {
  type: "listItem";
  content?: RichTextBlock[];
}

export interface RichTextTableRow {
  type: "tableRow";
  content?: RichTextTableCell[];
}

export interface RichTextTableCell {
  type: "tableHeader" | "tableCell";
  attrs: { colspan: number; rowspan: number };
  content?: RichTextBlock[];
}

export type RichTextInline =
  RichTextText | { type: "hardBreak"; marks?: RichTextMark[] } | RichTextImage;

export interface RichTextText {
  type: "text";
  text: string;
  marks?: RichTextMark[];
}

/** An image; it carries marks only inside a paragraph or heading. */
export interface RichTextImage {
  type: "image";
  attrs: { asset: AssetRef };
  marks?: RichTextMark[];
}

/** A video, with the value an embed field has. */
export interface RichTextEmbed {
  type: "embed";
  attrs: { embed: EmbedValue };
}

export type RichTextMark =
  | { type: "bold" | "italic" | "underline" | "strike" | "code" }
  | {
      type: "link";
      attrs: { href: string; leaf: string | null; new_tab: boolean; asset?: LinkedAsset };
    };

export type RichTextNodeType =
  | "paragraph"
  | "heading"
  | "blockquote"
  | "bulletList"
  | "orderedList"
  | "listItem"
  | "codeBlock"
  | "horizontalRule"
  | "hardBreak"
  | "image"
  | "embed"
  | "table"
  | "tableRow"
  | "tableHeader"
  | "tableCell";

export type RichTextMarkType = "bold" | "italic" | "underline" | "strike" | "code" | "link";

/**
 * The element structure of a rich text document without tag names: marks wrap their run, and
 * every node's `key` is its index among its parent's children, prefixed by the parent's key and a
 * dot.
 */
export type RichTextTreeNode =
  | {
      kind: "node";
      key: string;
      type: RichTextNodeType;
      attrs: Record<string, unknown>;
      children: RichTextTreeNode[];
    }
  | {
      kind: "mark";
      key: string;
      type: RichTextMarkType;
      attrs: Record<string, unknown>;
      children: RichTextTreeNode[];
    }
  | { kind: "text"; key: string; text: string };

/** What the mapping of fields to props values needs to know about one content type. */
export interface PropsPlan {
  /** The content type handle. */
  content_type: string;
  /** The handle of the field that is the title source, when it is one text field. */
  title_field: string | null;
  /** The handle of the first field whose struct is the built-in Seo group. */
  seo_field: string | null;
  /** The content type's fields in declaration order. */
  root: FieldPlan[];
  /** Every block type reachable from the content type, by block handle. */
  blocks: Record<string, FieldPlan[]>;
  /** Every field group and list item struct reachable, by handle. */
  structs: Record<string, FieldPlan[]>;
}

/** One field of a plan. */
export interface FieldPlan {
  handle: string;
  type:
    | "text"
    | "rich-text"
    | "number"
    | "boolean"
    | "date-time"
    | "email"
    | "select"
    | "multi-select"
    | "relation"
    | "asset"
    | "link"
    | "embed"
    | "blocks"
    | "struct"
    | "list";
  /** A relation or asset field that holds several values. */
  multiple?: boolean;
  /** A relation declared `full`: its targets take their full form from `refs.full`. */
  full?: boolean;
  /** Struct and list: the struct handle. */
  of?: string;
  /** Blocks: the allowed block handles. */
  allow?: string[];
}

/** How a page is being previewed; null outside preview. */
export interface PreviewInfo {
  leaf_id: string;
  site: string;
  mode: "client-merge" | "autosave-reload";
  admin_origin: string;
  /** The plan of the previewed leaf's content type; null in autosave-reload. */
  plan: PropsPlan | null;
  og_image_transform: string | null;
  /** Test mode only: the bridge sends no ready message. */
  suppress_ready?: true;
}

/** The unsaved state of a leaf's form: its whole fields and the references they need. */
export interface PreviewProps {
  fields: Record<string, unknown>;
  refs: PreviewRefs;
}

/** The resolved forms of references, by identifier. */
export interface PreviewRefs {
  leaves: Record<string, LeafRef>;
  assets: Record<string, AssetRef>;
  /** The full forms of the leaves that `full` relations refer to; absent when there are none. */
  full?: Record<string, FullLeafRef>;
}

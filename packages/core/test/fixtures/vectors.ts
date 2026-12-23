// The shared vectors of `test-vectors/`, which the Rust tests read too.

import props from "../../test-vectors/props.json";
import richText from "../../test-vectors/rich-text.json";
import urls from "../../test-vectors/urls.json";
import head from "../../test-vectors/head.json";
import embeds from "../../test-vectors/embeds.json";

export interface PropsCase {
  name: string;
  plan: import("@oxleaf/core").PropsPlan;
  fields: Record<string, unknown>;
  refs: import("@oxleaf/core").PreviewRefs;
  expected: Record<string, unknown>;
}

export interface RichTextCase {
  name: string;
  stored: unknown;
  refs: import("@oxleaf/core").PreviewRefs;
  resolved: import("@oxleaf/core").RichTextDoc | null;
  image_transform: string | null;
  /** Null for a document with a video, whose player is each renderer's own. */
  html: string | null;
}

export interface UrlCase {
  url: string;
  policy: import("@oxleaf/core").UrlPolicy;
  expected: string | null;
}

export interface HeadCase {
  name: string;
  input: Parameters<typeof import("@oxleaf/core").deriveSeo>[0];
  seo: import("@oxleaf/core").SeoProps;
}

export interface EmbedCase {
  name: string;
  /** An embed value, also one that no save has checked. */
  embed: unknown;
  /** The provider's player, or null when the value names no video. */
  player: { src: string; title: string; html: string } | null;
}

export const propsCases = props as unknown as PropsCase[];
export const richTextCases = richText as unknown as RichTextCase[];
/** The cases that every renderer gives the same HTML for. */
export const richTextHtmlCases = richTextCases.filter(
  (vector): vector is RichTextCase & { html: string } => vector.html !== null,
);
export const urlCases = urls as unknown as UrlCase[];
export const headCases = head as unknown as HeadCase[];
export const embedCases = embeds as EmbedCase[];

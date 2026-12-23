// The editor's extensions, built from a rich text field's profile: a node or mark the profile does
// not list is not registered, so its input rule, shortcut, paste rule and control do not exist.

import { Mark, mergeAttributes, Node, type AnyExtension } from "@tiptap/core";
import { Blockquote } from "@tiptap/extension-blockquote";
import { Bold } from "@tiptap/extension-bold";
import { Code } from "@tiptap/extension-code";
import { CodeBlock } from "@tiptap/extension-code-block";
import { Document } from "@tiptap/extension-document";
import { HardBreak } from "@tiptap/extension-hard-break";
import { Heading, type Level } from "@tiptap/extension-heading";
import { HorizontalRule } from "@tiptap/extension-horizontal-rule";
import { Italic } from "@tiptap/extension-italic";
import { BulletList, ListItem, OrderedList } from "@tiptap/extension-list";
import { Paragraph } from "@tiptap/extension-paragraph";
import { Strike } from "@tiptap/extension-strike";
import { Text } from "@tiptap/extension-text";
import { Underline } from "@tiptap/extension-underline";
import { Dropcursor, Gapcursor, UndoRedo } from "@tiptap/extensions";
import { embedOf, newEmbed, PROVIDER_NAMES, type Embed, type Provider } from "../form/embed";
import { CODE_LANGUAGE } from "../form/validation/richtext";
import { validUrl } from "../form/validation/rules";
import { t } from "../i18n";
import { linkOfMark } from "./normalize";
import type { RichTextProfile } from "./profile";

interface LinkOptions {
  linkTypes: readonly string[];
  schemes: readonly string[];
}

/** Every link member is an attribute; the field keeps only the members of the link's type. */
const LINK_ATTRIBUTES = [
  "type",
  "leaf",
  "suffix",
  "asset",
  "url",
  "new_tab",
  "email",
  "phone",
] as const;

/**
 * The `link` mark stores internal pages and assets by identifier. It renders as an `a` without
 * `href`, so a click selects instead of following. A pasted `a` keeps its link when its `href`
 * is an allowed URL or fragment and the field allows `url` links.
 */
export const OxleafLink = Mark.create<LinkOptions>({
  name: "link",
  inclusive: false,

  addOptions() {
    return { linkTypes: [], schemes: ["http", "https"] };
  },

  addAttributes() {
    return Object.fromEntries(
      LINK_ATTRIBUTES.map((name) => [name, { default: null, rendered: false }]),
    );
  },

  parseHTML() {
    const allowed = (link: Record<string, unknown> | null): Record<string, unknown> | false =>
      link !== null && this.options.linkTypes.includes(String(link["type"])) ? link : false;
    return [
      {
        tag: "a[data-oxleaf-link]",
        priority: 60,
        getAttrs: (element) => {
          try {
            return allowed(linkOfMark(JSON.parse(element.getAttribute("data-oxleaf-link") ?? "")));
          } catch {
            return false;
          }
        },
      },
      {
        tag: "a[href]",
        getAttrs: (element) => {
          const href = element.getAttribute("href") ?? "";
          if (!validUrl(href, this.options.schemes)) return false;
          return allowed({
            type: "url",
            url: href,
            new_tab: element.getAttribute("target") === "_blank",
          });
        },
      },
    ];
  },

  renderHTML({ mark, HTMLAttributes }) {
    const link = linkOfMark(mark.attrs);
    return [
      "a",
      mergeAttributes(HTMLAttributes, {
        "data-oxleaf-link": JSON.stringify(link ?? {}),
        class: "text-accent underline",
      }),
      0,
    ];
  },
});

/**
 * The `codeBlock` node, whose `language` is `null` or a valid language name: a pasted
 * `<pre><code class="language-…">` keeps its language only when the name is valid.
 */
export const OxleafCodeBlock = CodeBlock.extend({
  addAttributes() {
    return {
      language: {
        default: null,
        rendered: false,
        parseHTML: (element: HTMLElement) => {
          const classes = element.firstElementChild?.classList ?? element.classList;
          const named = [...classes].find((name) => name.startsWith("language-"));
          const language = named?.slice("language-".length) ?? "";
          return CODE_LANGUAGE.test(language) ? language : null;
        },
      },
    };
  },
});

/** What the editor shows for an image or poster: its thumbnail and alt text, from the form. */
export interface ImageThumbnail {
  /** The asset's thumbnail and alt text as the form's reference store holds them now. */
  of: (asset: string) => { src: string | null; alt: string };
  /** Calls `listener` whenever the reference store changed; returns its removal. */
  subscribe: (listener: () => void) => () => void;
}

/**
 * The `image` node: an asset reference, without URL, alt text or size. A pasted `img` is dropped;
 * an image enters through the picker, or as the `figure[data-oxleaf-image]` this node renders,
 * pasted from an Oxleaf editor (of another leaf too, whose asset the form may not know yet: the
 * field then looks it up). The editor shows the asset's thumbnail from the form's reference store
 * (`thumbnail`), and shows it again whenever the store changes: a summary looked up after the node
 * was drawn fills in its image.
 */
export const OxleafImage = Node.create<{ thumbnail: ImageThumbnail | null }>({
  name: "image",
  group: "block",
  atom: true,
  draggable: true,

  addOptions() {
    return { thumbnail: null };
  },

  addAttributes() {
    return { asset: { default: null, rendered: false } };
  },

  parseHTML() {
    return [
      {
        tag: "figure[data-oxleaf-image]",
        getAttrs: (element) => ({ asset: element.getAttribute("data-oxleaf-image") }),
      },
    ];
  },

  renderHTML({ node }) {
    return [
      "figure",
      {
        "data-oxleaf-image": String(node.attrs["asset"] ?? ""),
        class: "my-2 h-16 w-24 rounded-md border border-border-default bg-surface-sunken",
      },
    ];
  },

  addNodeView() {
    const thumbnail = this.options.thumbnail;
    return ({ node }) => {
      const asset = String(node.attrs["asset"] ?? "");
      const dom = document.createElement("figure");
      dom.setAttribute("data-oxleaf-image", asset);
      dom.className =
        "my-2 h-16 w-24 overflow-hidden rounded-md border border-border-default bg-surface-sunken";
      const draw = () => {
        const shown = thumbnail?.of(asset);
        const current = dom.querySelector("img");
        if (shown?.src === null || shown?.src === undefined) {
          current?.remove();
          return;
        }
        const img = current ?? dom.appendChild(document.createElement("img"));
        if (img.getAttribute("src") !== shown.src) img.src = shown.src;
        img.alt = shown.alt;
        img.className = "h-full w-full object-cover";
      };
      draw();
      const stop = thumbnail?.subscribe(draw);
      return {
        dom,
        destroy: () => {
          stop?.();
        },
      };
    };
  },
});

/** The members of an embed with the value each has when the document lacks it. */
const EMBED_DEFAULTS = {
  ...newEmbed({ provider: "youtube", id: "", hash: null, start: null, url: "" }),
  provider: null,
  id: null,
  url: null,
};

/**
 * The `embed` node: a video, whose attributes are the value of an embed field. It enters through
 * the "Video" dialog, or as the `figure[data-oxleaf-embed]` this node renders, pasted from an Oxleaf
 * editor; a pasted `iframe` is dropped. The editor shows its image, title and provider, never the
 * provider's player.
 */
export const OxleafEmbed = Node.create<{ thumbnail: ImageThumbnail | null }>({
  name: "embed",
  group: "block",
  atom: true,
  draggable: true,

  addOptions() {
    return { thumbnail: null };
  },

  addAttributes() {
    return Object.fromEntries(
      Object.entries(EMBED_DEFAULTS).map(([name, value]) => [
        name,
        { default: value, rendered: false },
      ]),
    );
  },

  parseHTML() {
    return [
      {
        tag: "figure[data-oxleaf-embed]",
        getAttrs: (element) => {
          try {
            const embed = embedOf(JSON.parse(element.getAttribute("data-oxleaf-embed") ?? ""));
            return embed === null ? false : { ...embed };
          } catch {
            return false;
          }
        },
      },
    ];
  },

  renderHTML({ node }) {
    return ["figure", { "data-oxleaf-embed": JSON.stringify(node.attrs) }];
  },

  addNodeView() {
    const thumbnail = this.options.thumbnail;
    return ({ node }) => {
      let embed = node.attrs as Embed;
      const dom = document.createElement("figure");
      dom.className =
        "my-2 flex max-w-md items-center gap-3 overflow-hidden rounded-md border border-border-default bg-surface-sunken p-2 text-sm";
      dom.contentEditable = "false";
      const image = document.createElement("span");
      image.className = "flex h-9 w-16 shrink-0 overflow-hidden rounded-sm bg-overlay";
      const texts = dom.appendChild(document.createElement("span"));
      texts.className = "flex min-w-0 flex-col";
      dom.prepend(image);
      const title = texts.appendChild(document.createElement("span"));
      const provider = texts.appendChild(document.createElement("span"));
      provider.className = "text-muted";
      const draw = () => {
        const untitled = embed.title.trim() === "";
        title.textContent = untitled ? t("validation.embedTitle") : embed.title;
        title.className = untitled ? "text-warning" : "truncate font-medium text-text";
        provider.textContent = PROVIDER_NAMES[embed.provider as Provider];
        const poster = embed.poster === null ? undefined : thumbnail?.of(embed.poster.asset);
        const current = image.querySelector("img");
        if (poster?.src === null || poster?.src === undefined) {
          current?.remove();
          return;
        }
        const img = current ?? image.appendChild(document.createElement("img"));
        if (img.getAttribute("src") !== poster.src) img.src = poster.src;
        // The title beside it names the video.
        img.alt = "";
        img.className = "h-full w-full object-cover";
      };
      draw();
      const stop = thumbnail?.subscribe(draw);
      return {
        dom,
        update: (next) => {
          if (next.type.name !== "embed") return false;
          embed = next.attrs as Embed;
          draw();
          return true;
        },
        destroy: () => {
          stop?.();
        },
      };
    };
  },
});

/**
 * The extensions of an editor for `profile`. Mark priorities follow `markOrder` (its first mark
 * the highest), so the editor lists a text node's marks in that order.
 */
export function buildExtensions(
  profile: RichTextProfile,
  markOrder: readonly string[],
  schemes: readonly string[],
  thumbnail: ImageThumbnail | null = null,
): AnyExtension[] {
  const priority = (mark: string): number => {
    const index = markOrder.indexOf(mark);
    return index < 0 ? 100 : 1000 - index;
  };
  const extensions: AnyExtension[] = [Document, Paragraph, Text, UndoRedo, Dropcursor, Gapcursor];
  for (const mark of profile.marks) {
    if (mark === "bold") extensions.push(Bold.extend({ priority: priority(mark) }));
    else if (mark === "italic") extensions.push(Italic.extend({ priority: priority(mark) }));
    else if (mark === "underline") extensions.push(Underline.extend({ priority: priority(mark) }));
    else if (mark === "strike") extensions.push(Strike.extend({ priority: priority(mark) }));
    else if (mark === "code") extensions.push(Code.extend({ priority: priority(mark) }));
    else if (mark === "link") {
      extensions.push(
        OxleafLink.configure({ linkTypes: profile.link_types, schemes }).extend({
          priority: priority(mark),
        }),
      );
    }
  }
  const nodes = new Set(profile.nodes);
  if (nodes.has("heading") && profile.heading_levels.length > 0) {
    extensions.push(Heading.configure({ levels: profile.heading_levels as Level[] }));
  }
  if (nodes.has("bulletList")) extensions.push(BulletList);
  if (nodes.has("orderedList")) extensions.push(OrderedList);
  if (nodes.has("listItem") || nodes.has("bulletList") || nodes.has("orderedList")) {
    extensions.push(ListItem);
  }
  if (nodes.has("blockquote")) extensions.push(Blockquote);
  if (nodes.has("codeBlock")) extensions.push(OxleafCodeBlock);
  if (nodes.has("horizontalRule")) extensions.push(HorizontalRule);
  if (nodes.has("image")) extensions.push(OxleafImage.configure({ thumbnail }));
  if (nodes.has("embed")) extensions.push(OxleafEmbed.configure({ thumbnail }));
  if (nodes.has("hardBreak")) extensions.push(HardBreak);
  return extensions;
}

// Leaf props, plans and assets shared by the tests of the frontend packages.

import type {
  AssetRef,
  LeafData,
  LeafProps,
  LeafRef,
  NotFoundProps,
  PreviewInfo,
  PreviewProps,
  PropsPlan,
} from "@oxleaf/core";

export const ORIGIN = "http://localhost:8000";
export const ADMIN_ORIGIN = "https://admin.test";

export const PAGE_ID = "11111111-1111-4111-8111-111111111111";
export const MENU_ID = "22222222-2222-4222-8222-222222222222";
export const HOME_ID = "33333333-3333-4333-8333-333333333333";
export const CONTACT_ID = "44444444-4444-4444-8444-444444444444";
export const IMAGE_ID = "55555555-5555-4555-8555-555555555555";
export const PDF_ID = "66666666-6666-4666-8666-666666666666";

export const QUOTE_1 = "b1000000-0000-4000-8000-000000000001";
export const TEXT_1 = "b1000000-0000-4000-8000-000000000002";
export const QUOTE_2 = "b1000000-0000-4000-8000-000000000003";
export const ITEM_HOME = "c1000000-0000-4000-8000-000000000001";
export const ITEM_CONTACT = "c1000000-0000-4000-8000-000000000002";

export const pagePlan: PropsPlan = {
  content_type: "page",
  title_field: "title",
  seo_field: null,
  root: [
    { handle: "title", type: "text" },
    { handle: "blocks", type: "blocks", allow: ["quote", "text", "columns"] },
  ],
  blocks: {
    quote: [
      { handle: "quote", type: "text" },
      { handle: "author", type: "text" },
    ],
    text: [{ handle: "body", type: "rich-text" }],
    columns: [{ handle: "columns", type: "blocks", allow: ["column"] }],
    column: [{ handle: "content", type: "blocks", allow: ["quote", "text"] }],
  },
  structs: {},
};

export const menuPlan: PropsPlan = {
  content_type: "menu",
  title_field: null,
  seo_field: null,
  root: [{ handle: "items", type: "list", of: "menu_item" }],
  blocks: {},
  structs: {
    menu_item: [
      { handle: "label", type: "text" },
      { handle: "link", type: "link" },
    ],
  },
};

export const homeRef: LeafRef = {
  id: HOME_ID,
  content_type: "page",
  title: "Home",
  href: "/",
  fields: { title: "Home" },
};

export const contactRef: LeafRef = {
  id: CONTACT_ID,
  content_type: "page",
  title: "Contact",
  href: "/contact",
  fields: { title: "Contact" },
};

function paragraph(text: string) {
  return {
    type: "doc" as const,
    content: [{ type: "paragraph" as const, content: [{ type: "text" as const, text }] }],
  };
}

function pageLink(ref: LeafRef) {
  return {
    type: "page" as const,
    href: ref.href as string,
    text: null,
    new_tab: false,
    leaf: { id: ref.id, content_type: ref.content_type, title: ref.title },
  };
}

export const menu: LeafData = {
  leaf: {
    id: MENU_ID,
    content_type: "menu",
    title: "Main menu",
    slug: "main-menu",
    path: "/_data/main-menu",
    href: null,
    url: null,
    published_at: "2026-11-10T09:00:00Z",
  },
  fields: {
    items: [
      { _uid: ITEM_HOME, label: "Home", link: pageLink(homeRef) },
      { _uid: ITEM_CONTACT, label: "Contact", link: pageLink(contactRef) },
    ],
  },
};

/** The leaf props of the page "About us" on `demo-en`. */
export const pageProps: LeafProps = {
  leaf: {
    id: PAGE_ID,
    content_type: "page",
    title: "About us",
    slug: "about",
    path: "/about",
    href: "/about",
    url: `${ORIGIN}/about`,
    published_at: "2026-11-10T09:05:00Z",
  },
  fields: {
    title: "About us",
    blocks: [
      { _uid: QUOTE_1, _type: "quote", quote: "Fast to run, fast to ship.", author: "Ada" },
      { _uid: TEXT_1, _type: "text", body: paragraph("Welcome to Oxleaf.") },
      { _uid: QUOTE_2, _type: "quote", quote: "Content first.", author: null },
    ],
  },
  site: { handle: "demo-en", name: "English", locale: "en", group: "demo", url: `${ORIGIN}/` },
  alternates: [
    { site: "demo-en", name: "English", locale: "en", url: `${ORIGIN}/about`, current: true },
    {
      site: "demo-nl",
      name: "Nederlands",
      locale: "nl",
      url: `${ORIGIN}/nl/over-ons`,
      current: false,
    },
  ],
  ancestors: [{ id: HOME_ID, content_type: "page", title: "Home", href: "/", fields: null }],
  seo: {
    title: "About us",
    description: null,
    canonical: `${ORIGIN}/about`,
    robots: null,
    og_image: null,
  },
  layout: { menu },
  data: {},
  preview: null,
};

/** The site and layout of `pageProps`. */
export const notFoundProps: NotFoundProps = { site: pageProps.site, layout: pageProps.layout };

const PLANS: Record<string, PropsPlan> = { [PAGE_ID]: pagePlan, [MENU_ID]: menuPlan };

/** The `preview` of a page previewed in client-merge mode from the admin at `ADMIN_ORIGIN`. */
export function previewInfo(leafId: string): PreviewInfo {
  return {
    leaf_id: leafId,
    site: "demo-en",
    mode: "client-merge",
    admin_origin: ADMIN_ORIGIN,
    plan: PLANS[leafId] ?? null,
    og_image_transform: null,
  };
}

/** `props` with the `preview` of the leaf with the given id. */
export function withPreview(props: LeafProps, leafId: string): LeafProps {
  return { ...props, preview: previewInfo(leafId) };
}

/** The unsaved form of the page: its blocks as stored, with this title. */
export function pageUpdate(title: string): PreviewProps {
  return {
    fields: {
      title,
      blocks: [
        { _uid: QUOTE_1, _type: "quote", quote: "Fast to run, fast to ship.", author: "Ada" },
        { _uid: TEXT_1, _type: "text", body: paragraph("Welcome to Oxleaf.") },
        { _uid: QUOTE_2, _type: "quote", quote: "Content first.", author: null },
      ],
    },
    refs: { leaves: {}, assets: {} },
  };
}

/** The unsaved form of the menu: its items as stored, with these labels. */
export function menuUpdate(home: string, contact: string): PreviewProps {
  return {
    fields: {
      items: [
        { _uid: ITEM_HOME, label: home, link: { type: "page", leaf: HOME_ID } },
        { _uid: ITEM_CONTACT, label: contact, link: { type: "page", leaf: CONTACT_ID } },
      ],
    },
    refs: { leaves: { [HOME_ID]: homeRef, [CONTACT_ID]: contactRef }, assets: {} },
  };
}

/** An image of 2400×1600 with the transform `card` in WebP and the fallback JPEG. */
export const imageAsset: AssetRef = {
  id: IMAGE_ID,
  kind: "image",
  filename: "hero-mountains.jpg",
  media_type: "image/jpeg",
  size: 421888,
  url: "https://cdn.example.com/assets/hero-mountains.jpg",
  width: 2400,
  height: 1600,
  alt: "Snowy mountains at sunrise",
  title: "",
  credit: "",
  focal_point: { x: 50, y: 40 },
  transforms: {
    card: {
      src: "https://cdn.example.com/t/card-600.jpg",
      width: 600,
      height: 400,
      sources: [
        {
          type: "image/webp",
          srcset:
            "https://cdn.example.com/t/card-600.webp 600w, https://cdn.example.com/t/card-1200.webp 1200w",
        },
        {
          type: "image/jpeg",
          srcset:
            "https://cdn.example.com/t/card-600.jpg 600w, https://cdn.example.com/t/card-1200.jpg 1200w",
        },
      ],
    },
  },
};

/** A PDF document. */
export const pdfAsset: AssetRef = {
  id: PDF_ID,
  kind: "document",
  filename: "price-list.pdf",
  media_type: "application/pdf",
  size: 52000,
  url: "https://cdn.example.com/assets/price-list.pdf",
  width: null,
  height: null,
  alt: "",
  title: "",
  credit: "",
  focal_point: null,
  transforms: {},
};

/** A copy of `value` in which every object and array is frozen. */
export function deepFreeze<T>(value: T): T {
  const copy = structuredClone(value);
  const freeze = (item: unknown): void => {
    if (typeof item !== "object" || item === null) return;
    Object.freeze(item);
    for (const child of Object.values(item)) freeze(child);
  };
  freeze(copy);
  return copy;
}

/**
 * A document with an unknown node around a paragraph, a heading with a level out of range and an
 * event handler attribute, a script link and an image without an asset.
 */
export const hostileDoc = {
  type: "doc",
  content: [
    {
      type: "iframe",
      attrs: { src: "https://evil.example" },
      content: [{ type: "paragraph", content: [{ type: "text", text: "in" }] }],
    },
    {
      type: "heading",
      attrs: { level: 9, onclick: "alert(1)" },
      content: [{ type: "text", text: "Title" }],
    },
    {
      type: "paragraph",
      content: [
        {
          type: "text",
          text: "click",
          marks: [
            { type: "link", attrs: { href: "javascript:alert(1)", leaf: null, new_tab: false } },
          ],
        },
      ],
    },
    { type: "image", attrs: { asset: "x" } },
  ],
} as unknown as import("@oxleaf/core").RichTextDoc;

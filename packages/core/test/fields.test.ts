import { expect, test } from "vitest";
import { applyPreviewUpdate, mapFields, type LeafProps, type PropsPlan } from "@oxleaf/core";
import { propsCases } from "./fixtures/vectors.ts";
import {
  MENU_ID,
  PAGE_ID,
  contactRef,
  deepFreeze,
  homeRef,
  menu,
  menuPlan,
  pageProps,
  pageUpdate,
  previewInfo,
  withPreview,
} from "./fixtures/props.ts";

test("AC-CORE-14 mapFields gives the expected fields of every vector", () => {
  for (const vector of propsCases) {
    expect(mapFields(vector.plan, vector.fields, vector.refs), vector.name).toEqual(
      vector.expected,
    );
  }
});

test("AC-CORE-17 the update of the page itself rebuilds its fields, title and SEO only", () => {
  const base = deepFreeze(withPreview(pageProps, PAGE_ID));
  const update = deepFreeze(pageUpdate("About us and more"));

  const result = applyPreviewUpdate(base, update);

  expect(result.leaf.title).toBe("About us and more");
  expect(result.fields["title"]).toBe("About us and more");
  expect(result.seo.title).toBe("About us and more");
  expect(result.seo.robots).toBe("noindex");
  expect(result.site).toBe(base.site);
  expect(result.alternates).toBe(base.alternates);
  expect(result.ancestors).toBe(base.ancestors);
  expect(result.data).toBe(base.data);
  expect(result.layout).toBe(base.layout);
  expect(result.preview).toBe(base.preview);
  expect(base.fields["title"]).toBe("About us");
});

test("AC-CORE-18 the update of a layout leaf replaces only that layout entry", () => {
  const items = ["Home", "About us", "News", "Contact"].map((label, index) => ({
    _uid: `c2000000-0000-4000-8000-00000000000${index + 1}`,
    label,
    link: { type: "page", leaf: index % 2 === 0 ? homeRef.id : contactRef.id },
  }));
  const settings = {
    leaf: {
      ...menu.leaf,
      id: "77777777-7777-4777-8777-777777777777",
      content_type: "settings",
      title: "Settings",
    },
    fields: { site_name: "Oxleaf Demo" },
  };
  const base: LeafProps = {
    ...pageProps,
    leaf: { ...pageProps.leaf, id: homeRef.id, title: "Home", path: "/", href: "/" },
    layout: { main_menu: { ...menu, fields: { items: [] } }, settings },
    preview: previewInfo(MENU_ID),
  };
  const update = {
    fields: {
      items: items.map((item, index) => (index === 2 ? { ...item, label: "Updates" } : item)),
    },
    refs: { leaves: { [homeRef.id]: homeRef, [contactRef.id]: contactRef }, assets: {} },
  };

  const result = applyPreviewUpdate(base, update);
  const mainMenu = result.layout["main_menu"] as { fields: { items: { label: string }[] } };

  expect(mainMenu.fields.items[2]?.label).toBe("Updates");
  expect(mainMenu.fields.items.map((item) => item.label)).toEqual([
    "Home",
    "About us",
    "Updates",
    "Contact",
  ]);
  expect(result.fields).toBe(base.fields);
  expect(result.layout["settings"]).toBe(base.layout["settings"]);
});

test("AC-CORE-19 props without preview, or without the previewed leaf, come back unchanged", () => {
  const update = { fields: { title: "X" }, refs: { leaves: {}, assets: {} } };
  const plain = pageProps;
  const elsewhere = {
    ...pageProps,
    preview: {
      ...previewInfo(PAGE_ID),
      leaf_id: "88888888-8888-4888-8888-888888888888",
      plan: menuPlan,
    },
  };

  expect(Object.is(applyPreviewUpdate(plain, update), plain)).toBe(true);
  expect(Object.is(applyPreviewUpdate(elsewhere, update), elsewhere)).toBe(true);
});

test("AC-CORE-20 references that refs lacks are absent", () => {
  const plan: PropsPlan = {
    content_type: "article",
    title_field: null,
    seo_field: null,
    root: [
      { handle: "category", type: "relation" },
      { handle: "related", type: "relation", multiple: true },
      { handle: "hero_image", type: "asset" },
    ],
    blocks: {},
    structs: {},
  };
  const [a, b, c, d] = [
    "a0000000-0000-4000-8000-00000000000a",
    "b0000000-0000-4000-8000-00000000000b",
    "c0000000-0000-4000-8000-00000000000c",
    "d0000000-0000-4000-8000-00000000000d",
  ];
  const refB = {
    id: b!,
    content_type: "article",
    title: "B",
    href: "/news/b",
    fields: { title: "B" },
  };

  const result = mapFields(
    plan,
    { category: a, related: [b, c], hero_image: d },
    { leaves: { [b!]: refB }, assets: {} },
  );

  expect(result).toEqual({ category: null, related: [refB], hero_image: null });
});

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { createSessionStore, SessionContext } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { id } from "../../tests/ux";
import View from "../routes/asset.detail";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const ADA_REF = { kind: "user", user: id("user.ada"), name: "Ada Admin" };

function sessionWith(capabilities: readonly string[]) {
  return {
    user: {
      id: id("user.ada"),
      name: "Ada Admin",
      email: "ada@oxleaf.test",
      admin_language: "en",
      theme: "system",
    },
    ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
    access: { capabilities: [...capabilities], sites: [] },
  };
}

const ADA = sessionWith(["assets.view", "assets.upload", "assets.edit", "assets.delete"]);
/** A viewer: may see the library and nothing more. */
const NORA = sessionWith(["assets.view"]);

/** `asset.heroMountains` as `asset_get` returns it, with its thumbnail. */
const HERO = {
  id: id("asset.heroMountains"),
  version: 1,
  filename: "hero-mountains.jpg",
  folder: "images",
  kind: "image",
  file_type: "jpg",
  media_type: "image/jpeg",
  size: 421888,
  width: 2400,
  height: 1600,
  transformable: true,
  focal_point: { x: 50, y: 40 },
  credit: "",
  url: "http://localhost:8000/storage/oxleaf-assets/assets/hero/hero-mountains.jpg",
  thumbnail_url:
    "http://localhost:8000/storage/oxleaf-assets/assets/hero/t/oxleaf-thumb/480x320-0f3a9c2b71de4410.jpg",
  meta: { "demo-en": { alt: "Snowy mountains at sunrise", title: "" } },
  editable_meta_sites: ["demo-en"],
  uploaded_by: ADA_REF,
  created_at: "2026-11-25T10:00:00Z",
  updated_by: ADA_REF,
  updated_at: "2026-11-25T10:00:00Z",
  transforms: [],
};

/** The loader's `preview` of the hero image: its signed ad-hoc size fitted inside 1600 × 800. */
const PREVIEW = `/__oxleaf/assets/i/${"a".repeat(43)}/${HERO.id}/w1600-h800-contain.jpg`;

/** A usage of the hero image through a block on `count` pages, plus one plain field. */
function usagesOn(count: number) {
  const pages = Array.from({ length: count }, (_, n) => ({
    leaf: `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`,
    site: "demo-en",
    title: `Page ${String(n + 1)}`,
    content_type: "page",
    field_paths: [`blocks.11111111-1111-4111-8111-${String(n).padStart(12, "0")}.image`],
    schema_paths: ["blocks.image.image"],
    in_draft: true,
    in_live: true,
  }));
  const article = {
    leaf: id("leaf.helloOxleaf"),
    site: "demo-en",
    title: "Hello Oxleaf",
    content_type: "article",
    field_paths: ["hero_image"],
    schema_paths: ["hero_image"],
    in_draft: true,
    in_live: true,
  };
  return { total: count + 1, hidden: 0, items: [...pages, article] };
}

type Usages = { total: number; hidden: number; items: ReturnType<typeof usagesOn>["items"] };

function renderDetail(
  usages: Usages,
  answers: Record<string, Answer> = {},
  session: typeof ADA = ADA,
  shown: { asset?: typeof HERO; preview?: string } = {},
) {
  const asset = shown.asset ?? HERO;
  const preview = shown.preview ?? PREVIEW;
  const data = createDataStub({
    leaf_get: () => Promise.resolve({ fields: {} }),
    ...answers,
  });
  const stub = createRouterStub({
    screen: "asset.detail",
    view: "asset.detail",
    params: { assetId: asset.id },
    props: { asset, usages, preview },
  });
  const store = createSessionStore(session);
  const tree = (current: Usages) => (
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={store}>
        <View props={{ asset, usages: current, preview }} />
      </SessionContext.Provider>
    </FormProviders>
  );
  const { rerender } = render(tree(usages));
  return {
    data,
    reload: (next: Usages) => {
      rerender(tree(next));
    },
  };
}

const documentReads = (data: ReturnType<typeof createDataStub>) =>
  data.calls.filter((call) => call.name === "leaf_get").length;

test("the asset detail lists its usages at once with their block labels and reads no usage document: not on load, not for the delete dialog, not after a reload", async () => {
  // A document read that never answers: rows that waited for documents would never show.
  const { data, reload } = renderDetail(usagesOn(2), {
    leaf_get: () => new Promise(() => {}),
  });

  expect(
    await screen.findByRole("link", { name: "Page 2 · English · Blocks › Image › Image" }),
  ).toBeTruthy();
  expect(screen.getByRole("link", { name: "Hello Oxleaf · English · Hero image" })).toBeTruthy();
  expect(documentReads(data)).toBe(0);

  reload(usagesOn(2));
  await userEvent.setup().click(screen.getByRole("button", { name: "Delete asset" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "hero-mountains.jpg can't be deleted",
  });

  expect(within(dialog).getAllByRole("link")).toHaveLength(3);
  expect(documentReads(data)).toBe(0);
});

test("a delete refused because the asset came into use lists the usages read after the refusal", async () => {
  const { data } = renderDetail(
    { total: 0, hidden: 0, items: [] },
    {
      asset_delete: () => Promise.reject(new AdminError("in_use", 409, "The asset is in use.")),
      asset_usages: () => Promise.resolve(usagesOn(1)),
    },
  );
  const user = userEvent.setup();

  await user.click(screen.getByRole("button", { name: "Delete asset" }));
  await user.click(
    within(
      await screen.findByRole("alertdialog", { name: "Move hero-mountains.jpg to the trash?" }),
    ).getByRole("button", { name: "Move to trash" }),
  );
  const dialog = await screen.findByRole("alertdialog", {
    name: "hero-mountains.jpg can't be deleted",
  });

  expect(within(dialog).getByText("It's used in 2 places. Remove it there first.")).toBeTruthy();
  await within(dialog).findByRole("link", { name: "Page 1 · English · Blocks › Image › Image" });
  expect(within(dialog).getAllByRole("link")).toHaveLength(2);
  expect(documentReads(data)).toBe(0);
});

test("AC-ADATA-56 Used in and the can't-be-deleted dialog of the asset detail link to the first 20 usages and count the rest", async () => {
  renderDetail(usagesOn(20));

  const heading = screen.getByRole("heading", { level: 2, name: "Used in (21)" });
  const list = heading.nextElementSibling;
  expect(list?.tagName).toBe("UL");
  const links = within(list as HTMLElement).getAllByRole("link");
  expect(links.map((link) => link.textContent)).toEqual(
    Array.from(
      { length: 20 },
      (_, n) => `Page ${String(n + 1)} · English · Blocks › Image › Image`,
    ),
  );
  expect(list?.nextElementSibling?.textContent).toBe("and 1 more");
  expect(screen.queryByRole("link", { name: "Hello Oxleaf · English · Hero image" })).toBeNull();

  await userEvent.setup().click(screen.getByRole("button", { name: "Delete asset" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "hero-mountains.jpg can't be deleted",
  });
  expect(within(dialog).getByText("It's used in 21 places. Remove it there first.")).toBeTruthy();
  expect(
    within(dialog)
      .getAllByRole("link")
      .map((link) => link.textContent),
  ).toEqual(links.map((link) => link.textContent));
  expect(within(dialog).getByText("and 1 more")).toBeTruthy();
});

test("the focal point editor shows the bounded preview, not the original file or the thumbnail", () => {
  renderDetail(usagesOn(0));

  const image = within(screen.getByRole("group", { name: "Focal point" })).getByRole("img");

  expect(image.getAttribute("src")).toBe(PREVIEW);
  expect(image.getAttribute("src")).not.toBe(HERO.url);
  expect(image.getAttribute("src")).not.toBe(HERO.thumbnail_url);
});

test("a user without assets.edit gets the asset form without Save", () => {
  renderDetail(usagesOn(0), {}, NORA);

  expect(screen.getByRole("textbox", { name: "Credit" })).toHaveProperty("readOnly", true);
  expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
});

test("when the bounded preview fails to load, the focal point editor shows the thumbnail, where a click still sets the point", async () => {
  // A thumbnail that loads, 200 × 100; a preview the endpoint refused (no image comes back).
  const thumbnail =
    "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='200' height='100'/>";
  renderDetail(usagesOn(0), {}, ADA, {
    asset: { ...HERO, thumbnail_url: thumbnail },
    preview: "data:image/jpeg;base64,AAAA",
  });
  const image = within(screen.getByRole("group", { name: "Focal point" })).getByRole("img");

  await waitFor(() => {
    expect(image.getAttribute("src")).toBe(thumbnail);
  });
  await waitFor(() => {
    expect((image as HTMLImageElement).complete && (image as HTMLImageElement).naturalWidth).toBe(
      200,
    );
  });
  const box = image.getBoundingClientRect();
  fireEvent.click(image, {
    clientX: box.left + box.width * 0.25,
    clientY: box.top + box.height * 0.75,
  });

  // ±1: the browser rounds the click to whole pixels (as AC-ADET-04 allows).
  expect(Math.abs(focalValue("Focal point X (%)") - 25)).toBeLessThanOrEqual(1);
  expect(Math.abs(focalValue("Focal point Y (%)") - 75)).toBeLessThanOrEqual(1);
});

/** The number in a focal point input. */
function focalValue(name: string): number {
  return Number(screen.getByRole<HTMLInputElement>("spinbutton", { name }).value);
}

import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test } from "vitest";
import { AdminError } from "../../data/errors";
import { createSessionStore, SessionContext } from "../../data/session";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { createDataStub } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { id } from "../../../tests/ux";
import { AssetPicker } from "./AssetPicker";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

const ADA = {
  user: {
    id: id("user.ada"),
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: ["assets.view"], sites: [] },
};

/** A library of 30 images, 30 documents and 20 videos, newest first in that order. */
const LIBRARY = [
  ...Array.from({ length: 30 }, (_, n) => ({ kind: "image", filename: `photo-${String(n)}.jpg` })),
  ...Array.from({ length: 30 }, (_, n) => ({ kind: "document", filename: `doc-${String(n)}.pdf` })),
  ...Array.from({ length: 20 }, (_, n) => ({ kind: "video", filename: `clip-${String(n)}.mp4` })),
].map((asset, n) => ({
  id: `asset-${String(n)}`,
  folder: "",
  file_type: asset.filename.split(".")[1] ?? "",
  media_type: "application/octet-stream",
  size: 1000,
  width: null,
  height: null,
  focal_point: null,
  credit: "",
  url: `http://localhost:8000/storage/oxleaf-assets/${asset.filename}`,
  thumbnail_url: null,
  meta: {},
  created_at: "2026-11-25T10:00:00Z",
  ...asset,
}));

/** `asset_list` as the server answers it: `type` and `types` filter, `total` counts the matches. */
function assetList(input: unknown) {
  const {
    type,
    types,
    page = 1,
    per_page = 50,
  } = input as {
    type?: string;
    types?: readonly string[];
    page?: number;
    per_page?: number;
  };
  const matches = LIBRARY.filter(
    (asset) =>
      (type === undefined || asset.kind === type) &&
      (types === undefined || types.includes(asset.kind)),
  );
  return Promise.resolve({
    items: matches.slice((page - 1) * per_page, page * per_page),
    total: matches.length,
    page,
    per_page,
  });
}

test("the picker of a field that accepts images and videos lists those kinds only, and Show more ends with the last of them", async () => {
  const data = createDataStub({
    asset_list: assetList,
    folder_list: () => Promise.resolve({ items: [] }),
  });
  render(
    <FormProviders data={data}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <AssetPicker
          open
          onClose={() => {}}
          title="Choose media"
          site="demo-en"
          accept={["image", "video"]}
          multiple={false}
          capacity={null}
          onPick={() => {}}
        />
      </SessionContext.Provider>
    </FormProviders>,
  );
  const listbox = await screen.findByRole("listbox", { name: "Choose media" });
  const user = userEvent.setup();

  await within(listbox).findByRole("option", { name: "photo-0.jpg" });
  expect(within(listbox).getAllByRole("option")).toHaveLength(48);
  await user.click(screen.getByRole("button", { name: "Show more" }));
  await within(listbox).findByRole("option", { name: "clip-19.mp4" });

  expect(within(listbox).getAllByRole("option")).toHaveLength(50);
  expect(within(listbox).queryByRole("option", { name: /\.pdf$/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
  const reads = data.calls.filter((call) => call.name === "asset_list");
  expect(reads.map((call) => call.input)).toEqual([
    { page: 1, per_page: 48, types: ["image", "video"] },
    { page: 2, per_page: 48, types: ["image", "video"] },
  ]);
});

test("a failed read shows the error and Try again, never an empty library", async () => {
  let fail = true;
  const data = createDataStub({
    asset_list: (input) =>
      fail ? Promise.reject(new AdminError("network", 0, "offline")) : assetList(input),
    folder_list: () => Promise.resolve({ items: [] }),
  });
  render(
    <FormProviders data={data} session={createSessionStore(ADA)}>
      <AssetPicker
        open
        onClose={() => {}}
        title="Choose image"
        site="demo-en"
        accept={["image"]}
        multiple={false}
        capacity={null}
        onPick={() => {}}
      />
    </FormProviders>,
  );
  const user = userEvent.setup();
  const retry = await screen.findByRole("button", { name: "Try again" });
  expect(screen.getByRole("alert").textContent).toContain("Something went wrong. Try again.");
  expect(screen.queryByText("Nothing found.")).toBeNull();

  fail = false;
  await user.click(retry);
  await screen.findByRole("option", { name: "photo-0.jpg" });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("searchbox"));
});

test("a refused read says so without Try again and reads the user's access again", async () => {
  const data = createDataStub({
    asset_list: () => Promise.reject(new AdminError("permission_denied", 403, "denied")),
    folder_list: () => Promise.resolve({ items: [] }),
    session_get: () => Promise.resolve(ADA),
  });
  render(
    <FormProviders data={data} session={createSessionStore(ADA)}>
      <AssetPicker
        open
        onClose={() => {}}
        title="Choose image"
        site="demo-en"
        accept={["image"]}
        multiple={false}
        capacity={null}
        onPick={() => {}}
      />
    </FormProviders>,
  );
  await screen.findByRole("alert");
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  expect(data.calls.filter((call) => call.name === "session_get")).toHaveLength(1);
});

import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test } from "vitest";
import { AdminError } from "../../data/errors";
import { createSessionStore, SessionContext } from "../../data/session";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import View from "../../routes/asset.detail";
import { createDataStub } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { createRouterStub } from "../../../tests/stubs/router";
import { id } from "../../../tests/ux";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

const ADA_REF = { kind: "user", user: id("user.ada"), name: "Ada Admin" };
const PAULA_REF = { kind: "user", user: id("user.paula"), name: "Paula Publisher" };
const ADA = {
  user: {
    id: id("user.ada"),
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: {
    capabilities: ["assets.view", "assets.upload", "assets.edit", "assets.delete"],
    sites: [],
  },
};

/** `asset.office` as `asset_get` returns it to `ada`: no alt text anywhere, empty credit. */
function office(changes: { version?: number; enAlt?: string } = {}) {
  return {
    id: id("asset.office"),
    version: changes.version ?? 1,
    filename: "office.png",
    folder: "images",
    kind: "image",
    file_type: "png",
    media_type: "image/png",
    size: 983040,
    width: 1600,
    height: 900,
    transformable: true,
    focal_point: { x: 50, y: 50 },
    credit: "",
    url: "http://localhost:8000/storage/oxleaf-assets/office.png",
    thumbnail_url: null,
    meta: {
      "demo-en": { alt: changes.enAlt ?? "", title: "" },
      "demo-nl": { alt: "", title: "" },
      "brand-b-en": { alt: "", title: "" },
    },
    editable_meta_sites: ["demo-en", "demo-nl", "brand-b-en"],
    uploaded_by: ADA_REF,
    created_at: "2026-11-25T10:00:00Z",
    updated_by: changes.enAlt === undefined ? ADA_REF : PAULA_REF,
    updated_at: changes.enAlt === undefined ? "2026-11-25T10:00:00Z" : "2026-12-01T12:00:00Z",
    transforms: [],
  };
}

test("AC-ASTATE-21 a stale asset save opens the conflict dialog with their alt text change and the three options", async () => {
  const props = { asset: office(), usages: { total: 0, hidden: 0, items: [] } };
  const data = createDataStub({
    asset_update: () =>
      Promise.reject(
        new AdminError("stale_version", 409, "The asset changed since version 1.", {
          current_version: 2,
          actor: PAULA_REF,
          at: "2026-12-01T12:00:00Z",
        }),
      ),
    asset_get: () => Promise.resolve(office({ version: 2, enAlt: "Office" })),
  });
  const stub = createRouterStub({
    screen: "asset.detail",
    view: "asset.detail",
    params: { assetId: id("asset.office") },
    props,
  });
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <View props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  const user = userEvent.setup();

  await user.type(screen.getByRole("textbox", { name: "Credit" }), "Photo: Ada");
  await user.click(screen.getByRole("button", { name: "Save" }));

  const dialog = await screen.findByRole("alertdialog", {
    name: "This item changed while you were editing",
  });
  const update = data.calls.find((call) => call.name === "asset_update");
  expect(update?.input).toEqual({
    asset: id("asset.office"),
    base_version: 1,
    credit: "Photo: Ada",
  });
  expect(data.calls.some((call) => call.name === "asset_get")).toBe(true);
  const theirs = within(dialog).getByRole("list", { name: "Changed only by Paula Publisher" });
  expect(
    within(theirs)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(["Alt text: English (Oxleaf Demo)"]);
  const both = within(dialog).getByRole("list", { name: "Changed by both of you" });
  expect(within(both).queryAllByRole("listitem")).toHaveLength(0);
  const options = within(dialog)
    .getAllByRole("button")
    .map((button) => button.textContent)
    .filter((name) => name !== "Cancel");
  expect(options).toEqual(["Merge changes", "Overwrite with mine", "Discard mine"]);
  expect(within(dialog).getAllByRole("button", { name: "Cancel" })).toHaveLength(1);
  // The edit stays in the form behind the modal dialog.
  expect(screen.getByRole("textbox", { name: "Credit", hidden: true })).toHaveProperty(
    "value",
    "Photo: Ada",
  );
});

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, test } from "vitest";
import { createSessionStore, SessionContext } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { id } from "../../tests/ux";
import View from "../routes/assets";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

/** The four folders of the UX fixture as `folder_list` lists them. */
const FOLDERS = {
  items: [
    { path: "archive", name: "archive", parent: "", asset_count: 0, folder_count: 0 },
    { path: "documents", name: "documents", parent: "", asset_count: 1, folder_count: 0 },
    { path: "images", name: "images", parent: "", asset_count: 3, folder_count: 1 },
    { path: "images/team", name: "team", parent: "images", asset_count: 1, folder_count: 0 },
  ],
};

function session(capabilities: readonly string[]) {
  return {
    user: {
      id: id("user.tess"),
      name: "Tess Translator",
      email: "tess@oxleaf.test",
      admin_language: "en",
      theme: "system",
    },
    ui_state: { last_site: "demo-nl", sidebar_collapsed: false, recent_leaves: [] },
    access: { capabilities: [...capabilities], sites: [] },
  };
}

function renderLibrary(capabilities: readonly string[]) {
  const props = { rows: { items: [], total: 0, page: 1, per_page: 50 }, folders: FOLDERS };
  const stub = createRouterStub({ screen: "assets", view: "assets", props });
  render(
    <FormProviders router={stub.router}>
      <SessionContext.Provider value={createSessionStore(session(capabilities))}>
        <View props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
}

test("a user without assets.upload gets the folder tree without an actions menu per folder", () => {
  renderLibrary(["assets.view", "assets.edit"]);

  expect(screen.getByRole("tree", { name: "Folders" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Actions for images" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Actions for archive" })).toBeNull();
});

test("a user with assets.upload has the actions menu of each folder", () => {
  renderLibrary(["assets.view", "assets.upload", "assets.edit"]);

  expect(screen.getByRole("button", { name: "Actions for images" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Actions for archive" })).toBeTruthy();
});

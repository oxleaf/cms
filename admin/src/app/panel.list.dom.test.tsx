import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createSessionStore, SessionContext } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { id } from "../../tests/ux";
import View from "../routes/panel.list";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** `ada`'s session on `demo-en`: the News panel with every leaf action. */
const SESSION = {
  user: {
    id: id("user.ada"),
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: {
    capabilities: [],
    sites: [
      {
        site: "demo-en",
        site_group: "demo",
        capabilities: [],
        leaf_actions: ["view", "edit", "publish", "delete", "move"],
        panels: [{ panel: "news", leaf_actions: ["view", "edit", "publish", "delete", "move"] }],
      },
    ],
  },
};

/** The News list with `rows`, at the URL query `query`. */
function renderList(rows: Record<string, unknown>, query: Record<string, string>) {
  const props = { rows, parent: { leaf: id("leaf.news") }, filter_options: {} };
  const router = createRouterStub({
    screen: "panel",
    view: "panel.list",
    params: { site: "demo-en", panel: "news" },
    query,
    props,
  });
  render(
    <FormProviders data={createDataStub()} router={router.router}>
      <SessionContext.Provider value={createSessionStore(SESSION)}>
        <View props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  return router;
}

test("a page past the last one goes to the last page in place, without an empty range", async () => {
  const router = renderList({ items: [], total: 20, page: 2, per_page: 20 }, { page: "2" });

  await vi.waitFor(() => {
    expect(router.navigations).toEqual([
      { to: "/admin/sites/demo-en/panels/news", opts: { replace: true } },
    ]);
  });
  expect(screen.queryByText("21–20 of 20")).toBeNull();
  expect(screen.queryByText("Page 2 of 1")).toBeNull();
});

test("a stale page link keeps the filters and lands on the last page that has rows", async () => {
  const router = renderList(
    { items: [], total: 45, page: 5, per_page: 20 },
    { status: "draft", page: "5" },
  );

  await vi.waitFor(() => {
    expect(router.navigations).toEqual([
      { to: "/admin/sites/demo-en/panels/news?status=draft&page=3", opts: { replace: true } },
    ]);
  });
});

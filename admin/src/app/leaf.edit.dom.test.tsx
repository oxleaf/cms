import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { SessionContext, createSessionStore } from "../data/session";
import { VersionContext, createVersionWatcher, type VersionWatcher } from "../data/version";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { uxDocument, type DocumentSnapshot } from "../../tests/ux";
import View from "../routes/leaf.edit";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
});

const ADA = {
  user: {
    id: "u-ada",
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: [], sites: [] },
};
const ALL = ["view", "edit", "publish", "delete", "move"];

function propsOf(doc: DocumentSnapshot, access: Record<string, string[]>) {
  return {
    leaf: doc,
    access,
    breadcrumb: { panel: "pages", ancestors: [] },
    refs: {},
    revision_count: 3,
  };
}

/**
 * The edit screen of a document as `ada`. `answers` may call `reload` to hand the screen new props,
 * as the router does before an action's dispatch resolves.
 */
function renderEditScreen(
  doc: DocumentSnapshot,
  access: Record<string, string[]>,
  answers: (reload: (next: DocumentSnapshot) => void) => Record<string, Answer> = () => ({}),
  watcher: VersionWatcher | null = null,
) {
  const session = createSessionStore(ADA);
  const holder = { reload: (_next: DocumentSnapshot) => {} };
  const data = createDataStub(
    answers((next) => {
      holder.reload(next);
    }),
  );
  const props = propsOf(doc, access);
  const stub = createRouterStub({
    screen: "leaf.edit",
    view: "leaf.edit",
    params: { site: doc.site, leafId: doc.leaf },
    props,
  });
  const ui = (current: Record<string, unknown>) => (
    <FormProviders data={data} router={stub.router}>
      <VersionContext.Provider value={watcher}>
        <SessionContext.Provider value={session}>
          <View props={current} />
        </SessionContext.Provider>
      </VersionContext.Provider>
    </FormProviders>
  );
  const view = render(ui(props));
  holder.reload = (next) => {
    view.rerender(ui(propsOf(next, access)));
  };
  return { data, stub };
}

function notifications(): string {
  return screen.getByRole("region", { name: "Notifications" }).textContent;
}

test("a copy from another site loads the copied draft without saying that someone else changed it", async () => {
  const copied = uxDocument("leaf.about@demo-nl");
  const before = structuredClone(copied);
  before.fields["blocks"] = (before.fields["blocks"] as Record<string, unknown>[]).filter(
    (block) => block["_type"] !== "quote",
  );
  copied.version = before.version + 1;
  copied["draft"] = {
    revision: 5,
    updated_at: "2026-12-01T12:00:00Z",
    updated_by: { kind: "user", user: "u-ada", name: "Ada Admin" },
  };
  const { data } = renderEditScreen(before, { "demo-en": ALL, "demo-nl": ALL }, (reload) => ({
    leaf_translate: () => {
      reload(copied);
      return Promise.resolve({
        leaf: copied.leaf,
        site: "demo-nl",
        source: "demo-en",
        mode: "fill_empty",
        changed: true,
        version: copied.version,
        fields_copied: 0,
        blocks_added: 1,
        blocks_removed: 0,
      });
    },
    leaf_get: () => Promise.resolve(copied),
  }));
  expect(screen.queryByRole("group", { name: /^Quote:/ })).toBeNull();

  await userEvent.click(screen.getByRole("button", { name: "More actions" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "Copy from site…" }));
  const dialog = await screen.findByRole("dialog", { name: "Copy content from another site" });
  await userEvent.click(within(dialog).getByRole("button", { name: "Copy" }));
  await within(dialog).findByText(
    "Copied 0 fields and added 1 block from English. Nothing is published.",
  );

  // The form takes the copied draft behind the result.
  await waitFor(() => {
    expect(screen.queryByRole("group", { name: /^Quote:/, hidden: true })).not.toBeNull();
  });
  await userEvent.click(within(dialog).getByRole("button", { name: "Close" }));

  expect(screen.getByRole("group", { name: /^Quote:/ })).toBeDefined();
  expect(notifications()).not.toContain("Updated with changes by");
  expect(data.calls.filter((call) => call.name === "leaf_translate")).toHaveLength(1);
});

test("disabling the current site while the form has unsaved changes asks to save them first", async () => {
  const { data } = renderEditScreen(uxDocument("leaf.services@demo-en"), {
    "demo-en": ALL,
    "demo-nl": ALL,
  });
  await userEvent.type(screen.getByRole("textbox", { name: "Title" }), " edited");

  await userEvent.click(screen.getByRole("switch", { name: "Enabled on English" }));
  const dialog = await screen.findByRole("alertdialog", { name: "Disable Services on English?" });
  const disable = within(dialog).getByRole("button", { name: "Disable" });
  expect(disable.getAttribute("aria-disabled")).toBe("true");
  const described = (disable.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((part) => document.getElementById(part)?.textContent ?? "")
    .join(" ");
  expect(described).toContain("Save your changes first.");
  await userEvent.click(disable);
  expect(data.calls.filter((call) => call.name === "leaf_disable")).toEqual([]);
  await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty("value", "Services edited");

  // Another site's document can be disabled: the form stays on the screen.
  await userEvent.click(screen.getByRole("switch", { name: "Enabled on Nederlands" }));
  const other = await screen.findByRole("alertdialog", { name: "Disable Services on Nederlands?" });
  await userEvent.click(within(other).getByRole("button", { name: "Disable" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.name === "leaf_disable")).toHaveLength(1);
  });
  expect(data.calls.find((call) => call.name === "leaf_disable")?.input).toEqual({
    leaf: uxDocument("leaf.services@demo-en").leaf,
    site: "demo-nl",
  });
});

test("after a response from another admin version, Save keeps a block key the tab's description lacks", async () => {
  const doc = uxDocument("leaf.about@demo-en");
  const hero = (doc.fields["blocks"] as Record<string, unknown>[])[0];
  if (hero === undefined) throw new Error("hero");
  hero["eyebrow"] = "Written by an agent";
  const watcher = createVersionWatcher("aaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbb");
  const { data } = renderEditScreen(
    doc,
    { "demo-en": ALL },
    () => ({ leaf_update: () => Promise.resolve({ version: doc.version + 1 }) }),
    watcher,
  );
  watcher.observe("aaaaaaaaaaaaaaaa.cccccccccccccccc");
  await userEvent.type(screen.getByRole("textbox", { name: "Title" }), " edited");
  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.name === "leaf_update")).toHaveLength(1);
  });
  const input = data.calls.find((call) => call.name === "leaf_update")?.input as {
    fields: Record<string, Record<string, unknown>[]>;
  };
  expect(input.fields["blocks"]?.[0]?.["eyebrow"]).toBe("Written by an agent");
});

test("More actions offers Move… for a leaf of a tree panel to a user with move, and only to such a user", async () => {
  const about = uxDocument("leaf.about@demo-en");
  const home = {
    leaf: about.parent,
    title: "Home",
    content_type: "home",
    path: "/",
    parent: null,
    children_panel: null,
  };
  const { data } = renderEditScreen(about, { "demo-en": ALL, "demo-nl": ALL }, () => ({
    tree_list: (input) =>
      Promise.resolve({
        items: (input as { parent?: string }).parent === undefined ? [home] : [],
        total: 1,
        page: 1,
        per_page: 100,
      }),
  }));

  await userEvent.click(screen.getByRole("button", { name: "More actions" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "Move…" }));

  const dialog = await screen.findByRole("dialog", { name: "Move About us" });
  expect(within(dialog).getByRole("combobox", { name: "New parent" })).toBeDefined();
  await waitFor(() => {
    expect(data.calls.some((call) => call.name === "tree_list")).toBe(true);
  });
  expect(data.calls.find((call) => call.name === "tree_list")?.input).toMatchObject({
    site: "demo-en",
    panel: "pages",
  });
  cleanup();

  renderEditScreen(about, {
    "demo-en": ["view", "edit", "publish", "delete"],
    "demo-nl": ["view", "edit", "publish", "delete"],
  });
  await userEvent.click(screen.getByRole("button", { name: "More actions" }));
  await screen.findByRole("menuitem", { name: "History" });
  expect(screen.queryByRole("menuitem", { name: "Move…" })).toBeNull();
});

test("the status card shows the status badge with its text", () => {
  renderEditScreen(uxDocument("leaf.services@demo-en"), { "demo-en": ALL, "demo-nl": ALL });

  const details = screen.getByRole("complementary", { name: "Details" });
  const text = within(details).getByText(/^Live since /);
  const card = text.parentElement;
  if (card === null) throw new Error("no status card");
  expect(within(card).getByText("Changed", { exact: true })).toBeDefined();
});

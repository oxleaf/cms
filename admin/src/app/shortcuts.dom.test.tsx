import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { createSessionStore, SessionContext } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import CreateView from "../routes/leaf.create";
import EditView from "../routes/leaf.edit";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { id, uxDocument } from "../../tests/ux";

// The window shortcuts of the leaf screens (UX 6.6): the platform's Mod key only, never with AltGr,
// and never for the screen's form while a dialog is open over it.

/** The platform's Mod key, as the browser running the test reports it. */
const MAC = /Mac|iPhone|iPad|iPod/.test(navigator.platform);
const MOD = MAC ? "Meta" : "Control";
const MOD_FLAG = MAC ? "metaKey" : "ctrlKey";
const OTHER_FLAG = MAC ? "ctrlKey" : "metaKey";
const ALL = ["view", "edit", "translate", "publish", "delete", "move"];

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

/** `ada`, who may edit in every panel of `demo-en`, so a relation picker offers "Create new". */
function adaSession() {
  return createSessionStore({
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
          leaf_actions: ALL,
          panels: ["pages", "news", "categories"].map((panel) => ({ panel, leaf_actions: ALL })),
        },
      ],
    },
  });
}

const ENGINEERING = {
  leaf: id("leaf.catEngineering"),
  title: "Engineering",
  content_type: "category",
  path: "/categories/engineering",
  status: "published",
};

/** The data client of these screens: a picker that lists Engineering, a create and a save. */
function dataStub() {
  return createDataStub({
    preview_url: () => Promise.resolve({ url: "about:blank", mode: "client-merge" }),
    refs_resolve: () => Promise.resolve({ leaves: {}, assets: {} }),
    leaf_search: () => Promise.resolve({ items: [ENGINEERING], total: 1, page: 1, per_page: 20 }),
    leaf_create: () =>
      Promise.resolve({ leaf: "33333333-3333-4333-8333-333333333333", version: 1 }),
    leaf_update: () => Promise.resolve({ version: 99 }),
  });
}

/** A router stub whose categories panel adds under the Categories leaf. */
function routerStub(initial: Parameters<typeof createRouterStub>[0]) {
  const stub = createRouterStub(initial);
  stub.screenProps = () => ({ parent: { leaf: id("leaf.categories") } });
  return stub;
}

/** The edit screen of Hello Oxleaf (`demo-en`) as `ada`. */
function renderHello() {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const props = {
    leaf: doc,
    access: { "demo-en": ALL },
    refs: { leaves: { [id("leaf.catProduct")]: { title: "Product" } }, assets: {} },
    revision_count: 2,
    breadcrumb: { panel: "news" },
  };
  const stub = routerStub({
    screen: "leaf.edit",
    view: "leaf.edit",
    params: { site: "demo-en", leafId: doc.leaf },
    query: {},
    props,
  });
  const data = dataStub();
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={adaSession()}>
        <EditView props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  return { data };
}

/** The "Add article" screen under News (`demo-en`) as `ada`. */
function renderNewArticle() {
  const props = {
    content_type: "article",
    parent: { leaf: id("leaf.news"), title: "News", path: "/news" },
    breadcrumb: { panel: "news" },
  };
  const stub = routerStub({
    screen: "leaf.create",
    view: "leaf.create",
    params: { site: "demo-en" },
    query: { type: "article", parent: id("leaf.news") },
    props,
  });
  const data = dataStub();
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={adaSession()}>
        <CreateView props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  return { data };
}

/** A keydown on the focused element, as the browser would send it. */
function press(init: KeyboardEventInit): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  (document.activeElement ?? document.body).dispatchEvent(event);
  return event;
}

function writes(data: ReturnType<typeof createDataStub>) {
  return data.calls.filter((call) => call.kind === "dispatch").map((call) => call.name);
}

/** Opens "Create new category" from the Category field's picker; returns the slide-over. */
async function openCategorySlideOver(user: ReturnType<typeof userEvent.setup>) {
  const field = screen.getByRole("group", { name: /^Category/ });
  await user.click(within(field).getByRole("button", { name: /^(Change|Choose category)$/ }));
  await user.click(await screen.findByRole("button", { name: "Create new category" }));
  const slideOver = await screen.findByRole("dialog", { name: "Add category" });
  await user.type(within(slideOver).getByRole("textbox", { name: "Title" }), "Design");
  return slideOver;
}

/** Discards the slide-over's title and leaves the picker with Escape. */
async function closeSlideOverAndPicker(user: ReturnType<typeof userEvent.setup>) {
  const slideOver = screen.getByRole("dialog", { name: "Add category" });
  await user.click(within(slideOver).getByRole("button", { name: "Cancel" }));
  const discard = await screen.findByRole("alertdialog", { name: "Discard changes?" });
  await user.click(within(discard).getByRole("button", { name: "Discard" }));
  await waitFor(() => {
    expect(document.querySelectorAll("[data-modal]")).toHaveLength(1);
  });
  await user.keyboard("{Escape}");
  await waitFor(() => {
    expect(document.querySelector("[data-modal]")).toBeNull();
  });
}

test("Mod+Alt+P with AltGr held leaves the preview closed and the key to the field", async () => {
  renderHello();
  const title = screen.getByRole("textbox", { name: "Title" });
  title.focus();

  // Windows reports AltGr as Ctrl+Alt with the AltGraph modifier.
  const altGr = press({
    key: "p",
    code: "KeyP",
    [MOD_FLAG]: true,
    altKey: true,
    modifierAltGraph: true,
  });
  expect(altGr.getModifierState("AltGraph")).toBe(true);
  await new Promise((resolve) => setTimeout(resolve));
  expect(altGr.defaultPrevented).toBe(false);
  expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();

  // Without AltGr the same keys toggle the preview.
  const mod = press({ key: "p", code: "KeyP", [MOD_FLAG]: true, altKey: true });
  expect(mod.defaultPrevented).toBe(true);
  expect(await screen.findByRole("region", { name: "Preview" })).toBeDefined();
});

test("only the platform's Mod key toggles the preview: the other modifier with Alt+P does nothing", async () => {
  renderHello();
  screen.getByRole("textbox", { name: "Title" }).focus();

  // On macOS this is Ctrl+Option+P, the VoiceOver pair; elsewhere the Windows or Super key.
  const other = press({ key: "p", code: "KeyP", [OTHER_FLAG]: true, altKey: true });
  await new Promise((resolve) => setTimeout(resolve));
  expect(other.defaultPrevented).toBe(false);
  expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();
});

test("Mod+S in the create slide-over over the edit screen saves neither form", async () => {
  const { data } = renderHello();
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Title" }), " edited");
  const slideOver = await openCategorySlideOver(user);

  // The admin still takes the key over from the browser's "Save page".
  const save = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  expect(save.defaultPrevented).toBe(true);
  // Mod+Alt+P leaves the preview behind the dialogs alone too.
  const toggle = press({ key: "p", code: "KeyP", [MOD_FLAG]: true, altKey: true });
  expect(toggle.defaultPrevented).toBe(false);
  await new Promise((resolve) => setTimeout(resolve));
  expect(screen.queryByRole("region", { name: "Preview", hidden: true })).toBeNull();

  expect(writes(data)).toEqual([]);
  expect(within(slideOver).getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Design",
  );

  // With the dialogs closed, Mod+S saves the leaf.
  await closeSlideOverAndPicker(user);
  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await waitFor(() => {
    expect(writes(data)).toEqual(["leaf_update"]);
  });
});

test("Mod+S in the create slide-over on the new-leaf screen creates nothing", async () => {
  const { data } = renderNewArticle();
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Title" }), "Launch");
  fireEvent.change(screen.getByLabelText(/^Published at/), {
    target: { value: "2026-12-01T10:00" },
  });
  // A valid article: Engineering as its category.
  const field = screen.getByRole("group", { name: /^Category/ });
  await user.click(within(field).getByRole("button", { name: "Choose category" }));
  const picker = await screen.findByRole("dialog", { name: "Choose category" });
  await user.click(await within(picker).findByRole("option", { name: /^Engineering/ }));
  await within(field).findByRole("button", { name: "Change" });
  const slideOver = await openCategorySlideOver(user);

  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await new Promise((resolve) => setTimeout(resolve));

  expect(writes(data)).toEqual([]);
  expect(within(slideOver).getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Design",
  );

  // With the dialogs closed, Mod+S creates the article.
  await closeSlideOverAndPicker(user);
  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await waitFor(() => {
    expect(writes(data)).toEqual(["leaf_create"]);
  });
  expect(data.calls.find((call) => call.name === "leaf_create")?.input).toMatchObject({
    content_type: "article",
  });
});

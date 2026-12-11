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
    leaf_delete_check: () => Promise.resolve({ child_count: 0, blocking: [], total: 0 }),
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

/** Opens the Category field's picker. */
async function openCategoryPicker(user: ReturnType<typeof userEvent.setup>) {
  const field = screen.getByRole("group", { name: /^Category/ });
  await user.click(within(field).getByRole("button", { name: /^(Change|Choose category)$/ }));
  return screen.findByRole("dialog", { name: "Choose category" });
}

/** Opens "Create new category" from the open picker and types a title; returns the slide-over. */
async function createFromPicker(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: "Create new category" }));
  const slideOver = await screen.findByRole("dialog", { name: "Add category" });
  await user.type(within(slideOver).getByRole("textbox", { name: "Title" }), "Design");
  return slideOver;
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

test("Mod+S in the create slide-over over the edit screen creates and selects, and does not save the leaf beneath", async () => {
  const { data } = renderHello();
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Title" }), " edited");

  // With only the picker open, Mod+S is taken from the browser and saves nothing.
  await openCategoryPicker(user);
  const underPicker = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  expect(underPicker.defaultPrevented).toBe(true);
  await new Promise((resolve) => setTimeout(resolve));
  expect(writes(data)).toEqual([]);
  expect(screen.getByRole("dialog", { name: "Choose category" })).toBeDefined();

  const slideOver = await createFromPicker(user);

  // Mod+Alt+P leaves the preview behind the dialogs alone.
  const toggle = press({ key: "p", code: "KeyP", [MOD_FLAG]: true, altKey: true });
  expect(toggle.defaultPrevented).toBe(false);
  await new Promise((resolve) => setTimeout(resolve));
  expect(screen.queryByRole("region", { name: "Preview", hidden: true })).toBeNull();
  expect(within(slideOver).getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Design",
  );

  // Mod+S is the slide-over's "Create and select", taken over from the browser's "Save page".
  const save = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  expect(save.defaultPrevented).toBe(true);
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Add category" })).toBeNull();
  });
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Choose category" })).toBeNull();
  });
  const field = screen.getByRole("group", { name: /^Category/ });
  expect(await within(field).findByText("Design")).toBeDefined();
  expect(writes(data)).toEqual(["leaf_create"]);
  expect(data.calls.find((call) => call.name === "leaf_create")?.input).toMatchObject({
    content_type: "category",
    parent: id("leaf.categories"),
  });
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Hello Oxleaf edited",
  );

  // With the dialogs closed, Mod+S saves the leaf, with the new category.
  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await waitFor(() => {
    expect(writes(data)).toEqual(["leaf_create", "leaf_update"]);
  });
  expect(data.calls.find((call) => call.name === "leaf_update")?.input).toMatchObject({
    fields: { category: "33333333-3333-4333-8333-333333333333" },
  });
});

test("Mod+S in the create slide-over on the new-leaf screen creates and selects the category, not the article", async () => {
  const { data } = renderNewArticle();
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Title" }), "Launch");
  fireEvent.change(screen.getByLabelText(/^Published at/), {
    target: { value: "2026-12-01T10:00" },
  });
  const field = screen.getByRole("group", { name: /^Category/ });

  // With only the picker open, Mod+S is taken from the browser and creates nothing.
  await openCategoryPicker(user);
  const underPicker = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  expect(underPicker.defaultPrevented).toBe(true);
  await new Promise((resolve) => setTimeout(resolve));
  expect(writes(data)).toEqual([]);
  expect(screen.getByRole("dialog", { name: "Choose category" })).toBeDefined();

  await createFromPicker(user);

  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Add category" })).toBeNull();
  });
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Choose category" })).toBeNull();
  });
  expect(await within(field).findByText("Design")).toBeDefined();
  expect(writes(data)).toEqual(["leaf_create"]);
  expect(data.calls.find((call) => call.name === "leaf_create")?.input).toMatchObject({
    content_type: "category",
  });

  // With the dialogs closed, Mod+S creates the article, with the new category.
  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await waitFor(() => {
    expect(writes(data)).toEqual(["leaf_create", "leaf_create"]);
  });
  expect(data.calls.filter((call) => call.name === "leaf_create")[1]?.input).toMatchObject({
    content_type: "article",
    fields: { category: "33333333-3333-4333-8333-333333333333" },
  });
});

test("Mod+S and Mod+Enter in a picker opened from the create slide-over's form leave the slide-over alone", async () => {
  const { data } = renderHello();
  const user = userEvent.setup();

  // "Related articles" › "Create new article": a create form with a relation field of its own.
  const related = screen.getByRole("group", { name: /^Related articles/ });
  await user.click(within(related).getByRole("button", { name: "Add article" }));
  await user.click(await screen.findByRole("button", { name: "Create new article" }));
  const slideOver = await screen.findByRole("dialog", { name: "Add article" });
  await user.type(within(slideOver).getByRole("textbox", { name: "Title" }), "Launch");
  const category = within(slideOver).getByRole("group", { name: /^Category/ });
  await user.click(within(category).getByRole("button", { name: "Choose category" }));
  const picker = await screen.findByRole("dialog", { name: "Choose category" });
  expect(picker.contains(document.activeElement)).toBe(true);

  // React key events bubble through portals: the slide-over must not take the picker's keys.
  const save = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  const enter = press({ key: "Enter", code: "Enter", [MOD_FLAG]: true });
  await new Promise((resolve) => setTimeout(resolve));
  expect(save.defaultPrevented).toBe(true);
  expect(enter.defaultPrevented).toBe(false);
  expect(writes(data)).toEqual([]);
  expect(screen.getByRole("dialog", { name: "Choose category" })).toBe(picker);
  expect(screen.getByRole("dialog", { name: "Add article", hidden: true })).toBe(slideOver);
  // Hidden from the accessibility tree while the picker is open over it.
  expect(within(slideOver).getByRole("textbox", { name: "Title", hidden: true })).toHaveProperty(
    "value",
    "Launch",
  );

  // In the slide-over itself, outside its form's fields (its title), Mod+S is "Create and select".
  await user.keyboard("{Escape}");
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Choose category" })).toBeNull();
  });
  slideOver.focus();
  expect(document.activeElement).toBe(slideOver);
  const own = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  expect(own.defaultPrevented).toBe(true);
  await waitFor(() => {
    expect(writes(data)).toEqual(["leaf_create"]);
  });
  expect(data.calls.find((call) => call.name === "leaf_create")?.input).toMatchObject({
    content_type: "article",
    fields: { title: "Launch" },
  });
});

test("Mod+S under an alert dialog over the edit screen saves nothing, and saves once it is closed", async () => {
  const { data } = renderHello();
  const user = userEvent.setup();
  await user.type(screen.getByRole("textbox", { name: "Title" }), " edited");
  await user.click(screen.getByRole("button", { name: "More actions" }));
  await user.click(await screen.findByRole("menuitem", { name: "Delete" }));
  const dialog = await screen.findByRole("alertdialog", { name: /to the trash\?$/ });

  const save = press({ key: "s", code: "KeyS", [MOD_FLAG]: true });
  expect(save.defaultPrevented).toBe(true);
  await new Promise((resolve) => setTimeout(resolve));
  expect(writes(data)).toEqual([]);
  expect(screen.getByRole("alertdialog", { name: /to the trash\?$/ })).toBe(dialog);

  await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() => {
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });
  await user.keyboard(`{${MOD}>}s{/${MOD}}`);
  await waitFor(() => {
    expect(writes(data)).toEqual(["leaf_update"]);
  });
});

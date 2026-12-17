// The fixture extension's leaf slots on the edit screen, and the descriptions read again after a
// language switch.

import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { App } from "../app/App";
import type { AdminRouter } from "../app/adminRouter";
import { loadChrome } from "../app/chromeLoader";
import { createAppRouter, createQueryClient } from "../app/router";
import { AdminError } from "../data/errors";
import { DescriptionContext } from "../data/resources";
import type { ScreenRequest } from "../data/screens";
import { SessionContext, createSessionStore, type SessionData } from "../data/session";
import { createVersionWatcher, VersionContext } from "../data/version";
import { loadLocale, setLanguage, setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import extensionSnapshot from "../../tests/fixtures/resources.gen.ext.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { sessionOf } from "../../tests/stubs/resource";
import { createRouterStub } from "../../tests/stubs/router";
import { id, uxDocument, type DocumentSnapshot } from "../../tests/ux";
import EditView from "../routes/leaf.edit";
import IndexView from "../routes/resource.index";
import type { ResourceDescription } from "./types";

const described = extensionSnapshot as unknown as ResourceDescription;

beforeAll(async () => {
  setMessages("en", english);
  // The document's boot loads the signed-in chrome before its first render; so do these tests.
  await loadChrome();
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** `ada`, who holds the shop's capabilities as the Administrator. */
function ada(): SessionData {
  const session = sessionOf("ada");
  return {
    ...session,
    access: {
      ...session.access,
      capabilities: [...session.access.capabilities, "shop.variants.view", "shop.variants.manage"],
    },
  };
}

/** `leaf.catEngineering` on `demo-en`: a category, whose content type has no tabs. */
function engineering(): DocumentSnapshot {
  const base = structuredClone(uxDocument("leaf.helloOxleaf@demo-en"));
  return {
    ...base,
    leaf: id("leaf.catEngineering"),
    content_type: "category",
    title: "Engineering",
    path: "/categories/engineering",
    slug: "engineering",
    fields: { title: "Engineering", description: "" },
  };
}

const EMPTY = { items: [], total: 0, page: 1, per_page: 20 };

/**
 * The edit screen of `doc` as `ada` with the descriptions `value`. The router records navigations
 * and asks the unsaved-changes guard before one, as the app's router does.
 */
function renderEditScreen(
  doc: DocumentSnapshot,
  options: {
    answers?: Record<string, Answer>;
    query?: Record<string, string>;
    value?: ResourceDescription;
  } = {},
) {
  const data = createDataStub(options.answers ?? {});
  const stub = createRouterStub({
    screen: "leaf.edit",
    view: "leaf.edit",
    params: { site: doc.site, leafId: doc.leaf },
    query: options.query ?? {},
  });
  let guard: (() => Promise<boolean>) | null = null;
  const router: AdminRouter = {
    ...stub.router,
    setGuard: (next) => {
      guard = next;
    },
    navigate: async (to, opts) => {
      if (guard !== null && !(await guard())) return;
      await stub.router.navigate(to, opts);
    },
  };
  const props = {
    leaf: doc,
    access: { [doc.site]: ["view", "edit", "publish", "delete", "move"] },
    breadcrumb: { panel: "pages", ancestors: [] },
    refs: {},
    revision_count: 3,
  };
  render(
    <FormProviders data={data} router={router}>
      <VersionContext.Provider value={null}>
        <SessionContext.Provider value={createSessionStore(ada())}>
          <DescriptionContext.Provider value={options.value ?? described}>
            <button
              type="button"
              onClick={() => {
                void router.navigate(`/admin/sites/${doc.site}/panels/news`);
              }}
            >
              News
            </button>
            <EditView props={props} />
          </DescriptionContext.Provider>
        </SessionContext.Provider>
      </VersionContext.Provider>
    </FormProviders>,
  );
  return { data, stub };
}

function tabNames(list: HTMLElement): string[] {
  return within(list)
    .getAllByRole("tab")
    .map((tab) => tab.textContent);
}

test("AC-ASLOT-03 a tab slot follows the type's tabs and a card ends the Details aside", async () => {
  const replace = vi.spyOn(window.history, "replaceState");
  renderEditScreen(uxDocument("leaf.helloOxleaf@demo-en"), {
    answers: { shop_variant_list: () => Promise.resolve(EMPTY) },
  });
  const sections = screen.getByRole("tablist", { name: "Sections" });
  expect(tabNames(sections)).toEqual(["Content", "SEO", "Variants"]);
  await userEvent.setup().click(within(sections).getByRole("tab", { name: "Variants" }));
  const last = replace.mock.calls.at(-1)?.[2];
  expect(new URL(String(last), window.location.href).searchParams.get("tab")).toBe("shop.variants");
  cleanup();

  renderEditScreen(uxDocument("leaf.about@demo-en"), {
    answers: { shop_variant_list: () => Promise.resolve(EMPTY) },
  });
  expect(tabNames(screen.getByRole("tablist", { name: "Sections" }))).toEqual(["Content", "SEO"]);
  const aside = screen.getByRole("complementary", { name: "Details" });
  const card = await within(aside).findByRole("region", { name: "Variants" });
  expect(aside.lastElementChild).toBe(card);
  // The section History ends the column before it.
  expect(card.previousElementSibling?.lastElementChild?.getAttribute("data-section")).toBe(
    "history",
  );
  cleanup();

  const onCategory: ResourceDescription = {
    ...described,
    slots: described.slots.map((slot) =>
      slot.kind === "tab" ? { ...slot, content_types: ["category"] } : slot,
    ),
  };
  renderEditScreen(engineering(), {
    answers: { shop_variant_list: () => Promise.resolve(EMPTY) },
    value: onCategory,
  });
  const tabs = screen.getByRole("tablist", { name: "Sections" });
  expect(tabNames(tabs)).toEqual(["Content", "Variants"]);
  const content = within(tabs).getByRole("tab", { name: "Content" });
  expect(content.getAttribute("aria-selected")).toBe("true");
  const panel = screen.getByRole("tabpanel");
  expect(within(panel).getByRole("textbox", { name: /^Title/ })).toBeTruthy();
  expect(within(panel).getByText("Description")).toBeTruthy();
});

test("AC-ASLOT-04 the tab reads its rows for the leaf and creates a variant of the leaf", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const { data } = renderEditScreen(doc, {
    query: { tab: "shop.variants" },
    answers: {
      shop_variant_list: () => Promise.resolve(EMPTY),
      shop_variant_create: (input) => Promise.resolve({ id: "v1", ...(input as object) }),
    },
  });
  await screen.findByText("No variants yet.");
  const reads = data.calls.filter((call) => call.name.startsWith("shop_"));
  expect(reads[0]).toEqual({
    kind: "read",
    name: "shop_variant_list",
    input: { leaf: doc.leaf, sort: "sku" },
  });
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "Add variant" }));
  const dialog = await screen.findByRole("dialog", { name: "Add variant" });
  expect(within(dialog).queryByText("Leaf")).toBeNull();
  await user.type(within(dialog).getByRole("textbox", { name: /^SKU/ }), "HO-RED");
  await user.type(within(dialog).getByRole("spinbutton", { name: /^Price/ }), "1999");
  await user.click(within(dialog).getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);
  });
  const created = data.calls.find((call) => call.name === "shop_variant_create");
  expect(created?.input).toMatchObject({ leaf: doc.leaf, sku: "HO-RED", price: 1999 });
});

test("a form opened from the tab slot sends the slot's leaf only for a field that takes it", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const variant = {
    id: "v1",
    leaf: doc.leaf,
    sku: "HO-RED",
    label: "Red",
    price: 1999,
    active: true,
    version: 4,
    updated_at: "2026-12-01T12:00:00Z",
  };
  const { data } = renderEditScreen(doc, {
    query: { tab: "shop.variants" },
    answers: {
      shop_variant_list: () =>
        Promise.resolve({ items: [variant], total: 1, page: 1, per_page: 20 }),
      shop_variant_update: (input) => Promise.resolve({ ...variant, ...(input as object) }),
      shop_variant_delete: () => Promise.resolve({ id: "v1" }),
    },
  });
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Actions for HO-RED" }));
  await user.click(await screen.findByRole("menuitem", { name: "Edit" }));
  const dialog = await screen.findByRole("dialog", { name: "Edit variant" });
  const label = within(dialog).getByRole("textbox", { name: /^Label/ });
  await user.clear(label);
  await user.type(label, "Crimson");
  await user.click(within(dialog).getByRole("button", { name: "Save" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);
  });
  // The update form has no field with the slot's leaf input, so it sends no `leaf`
  // (admin-resources.md 11.3): `shop_variant_update` denies unknown members.
  expect(data.calls.find((call) => call.name === "shop_variant_update")?.input).toEqual({
    variant: "v1",
    base_version: 4,
    label: "Crimson",
    price: 1999,
    active: true,
  });

  await user.click(await screen.findByRole("button", { name: "Actions for HO-RED" }));
  await user.click(await screen.findByRole("menuitem", { name: "Delete" }));
  const confirm = await screen.findByRole("alertdialog", { name: "Delete HO-RED?" });
  await user.click(within(confirm).getByRole("button", { name: "Delete" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(2);
  });
  expect(data.calls.find((call) => call.name === "shop_variant_delete")?.input).toEqual({
    variant: "v1",
  });
});

test("AC-ASLOT-05 the slot never touches the leaf form or its guard", async () => {
  for (const edited of [false, true]) {
    const doc = uxDocument("leaf.helloOxleaf@demo-en");
    const { stub } = renderEditScreen(doc, {
      answers: {
        shop_variant_list: () => Promise.resolve(EMPTY),
        shop_variant_create: (input) => Promise.resolve({ id: "v1", ...(input as object) }),
      },
    });
    const user = userEvent.setup();
    if (edited) {
      const title = screen.getByRole("textbox", { name: /^Title/ });
      await user.type(title, " again");
    }
    await user.click(screen.getByRole("tab", { name: "Variants" }));
    await user.click(await screen.findByRole("button", { name: "Add variant" }));
    const dialog = await screen.findByRole("dialog", { name: "Add variant" });
    await user.type(within(dialog).getByRole("textbox", { name: /^SKU/ }), "HO-RED");
    await user.type(within(dialog).getByRole("spinbutton", { name: /^Price/ }), "1999");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: "Add variant" })).toBeNull();
    });
    await user.click(screen.getByRole("button", { name: "News" }));
    if (edited) {
      const ask = await screen.findByRole("alertdialog", { name: "Leave without saving?" });
      expect(screen.getByText("Unsaved changes")).toBeTruthy();
      expect(stub.navigations).toHaveLength(0);
      await user.click(within(ask).getByRole("button", { name: "Stay" }));
      await user.click(screen.getByRole("tab", { name: "Content" }));
      expect(screen.getByRole<HTMLInputElement>("textbox", { name: /^Title/ }).value).toBe(
        "Hello Oxleaf again",
      );
    } else {
      await waitFor(() => {
        expect(stub.navigations).toHaveLength(1);
      });
      expect(screen.queryByRole("alertdialog", { name: "Leave without saving?" })).toBeNull();
      expect(screen.queryByText("Unsaved changes")).toBeNull();
    }
    cleanup();
  }
});

test("AC-ASLOT-06 a card shows its first rows, the count and the header controls", async () => {
  const doc = uxDocument("leaf.about@demo-en");
  const row = (n: number) => ({
    id: `v${String(n)}`,
    leaf: doc.leaf,
    sku: `AB-${String(n)}`,
    label: "",
    price: 100,
    active: true,
    version: 1,
    updated_at: "2026-12-01T12:00:00Z",
  });
  const { data } = renderEditScreen(doc, {
    answers: {
      shop_variant_list: () =>
        Promise.resolve({ items: [row(1), row(2), row(3)], total: 7, page: 1, per_page: 3 }),
    },
  });
  const card = await screen.findByRole("region", { name: "Variants" });
  await within(card).findByText("7 variants");
  expect(within(card).getAllByRole("row").slice(1)).toHaveLength(3);
  expect(within(card).getByRole("button", { name: "Add variant" })).toBeTruthy();
  const read = data.calls.find((call) => call.name === "shop_variant_list");
  expect(read?.input).toMatchObject({ leaf: doc.leaf, per_page: 3 });
});

test("AC-AEXT-10 a language switch reads the descriptions again and reloads a resource screen", async () => {
  await loadLocale("en");
  const dutch = structuredClone(extensionSnapshot) as unknown as ResourceDescription;
  const variants = dutch.resources.find((entry) => entry.handle === "shop.variants");
  if (variants === undefined) throw new Error("no shop.variants");
  (variants as { label: unknown }).label = { text: "Varianten" };
  const fetched: ScreenRequest[] = [];
  const reload = vi.fn();
  const { router, adapter } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen: (request) => {
      fetched.push(request);
      return Promise.resolve({
        kind: "view",
        view: "resource.index",
        props: { resource: "shop.variants", data: { rows: EMPTY } },
      });
    },
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload },
    initial: {
      screen: "resource.index",
      view: "resource.index",
      params: { namespace: "shop", resource: "variants" },
      query: {},
      props: { resource: "shop.variants", data: { rows: EMPTY } },
    },
  });
  router.history.replace("/admin/shop/variants");
  const data = createDataStub({ resource_describe: () => Promise.resolve(dutch) });
  render(
    <App
      router={router}
      adapter={adapter}
      loadView={() => Promise.resolve(IndexView)}
      data={data}
      session={createSessionStore(ada())}
      description={described}
    />,
  );
  expect(await screen.findByRole("heading", { level: 1, name: "Variants" })).toBeTruthy();
  const before = fetched.length;

  await act(async () => {
    await setLanguage("nl");
  });

  expect(data.calls.filter((call) => call.name === "resource_describe")).toHaveLength(1);
  expect(fetched.length - before).toBe(1);
  expect(await screen.findByRole("heading", { level: 1, name: "Varianten" })).toBeTruthy();
  expect(reload).not.toHaveBeenCalled();
  await act(async () => {
    await setLanguage("en");
  });
});

/** The inputs of the slot's reads of `shop_variant_list`, oldest first. */
function variantReads(data: { calls: { name: string; input: unknown }[] }): unknown[] {
  return data.calls.filter((call) => call.name === "shop_variant_list").map((call) => call.input);
}

test("the slot reads as the index loader does: fixed input, default sort and typed filters", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const value = structuredClone(extensionSnapshot) as unknown as ResourceDescription;
  const variants = value.resources.find((entry) => entry.handle === "shop.variants");
  if (variants === undefined) throw new Error("no shop.variants");
  // A fixed input member of the table, as a description may give one.
  (variants.index as { input: unknown }).input = { channel: { value: "web" } };
  const { data } = renderEditScreen(doc, {
    query: { tab: "shop.variants" },
    value,
    answers: { shop_variant_list: () => Promise.resolve(EMPTY) },
  });
  await screen.findByText("No variants yet.");
  const user = userEvent.setup();
  await user.click(screen.getByRole("radio", { name: "Inactive" }));
  await waitFor(() => {
    expect(variantReads(data)).toHaveLength(2);
  });
  await user.click(screen.getByRole("radio", { name: "Active" }));
  await waitFor(() => {
    expect(variantReads(data)).toHaveLength(3);
  });
  // The radio's values are text; the read takes the boolean its input schema gives `active`.
  expect(variantReads(data)).toEqual([
    { channel: "web", sort: "sku", leaf: doc.leaf },
    { channel: "web", sort: "sku", active: false, leaf: doc.leaf },
    { channel: "web", sort: "sku", active: true, leaf: doc.leaf },
  ]);
});

test("a failed slot read shows its error and Try again; an empty answer the empty state", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  let failing = true;
  const { data } = renderEditScreen(doc, {
    query: { tab: "shop.variants" },
    answers: {
      shop_variant_list: () =>
        failing ? Promise.reject(new AdminError("internal", 500, "boom")) : Promise.resolve(EMPTY),
    },
  });
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(screen.queryByText("No variants yet.")).toBeNull();
  expect(screen.queryByText("No variants match these filters.")).toBeNull();
  expect(screen.getByRole("button", { name: "Add variant" })).toBeTruthy();

  failing = false;
  await userEvent.setup().click(within(alert).getByRole("button", { name: "Try again" }));
  await screen.findByText("No variants yet.");
  expect(screen.queryByText("Something went wrong. Try again.")).toBeNull();
  expect(variantReads(data)).toHaveLength(2);
});

test("Reload in the conflict dialog of a slot's form reads the slot's rows again", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const variant = {
    id: "v1",
    leaf: doc.leaf,
    sku: "HO-RED",
    label: "Red",
    price: 1999,
    active: true,
    version: 4,
    updated_at: "2026-12-01T12:00:00Z",
  };
  const theirs = { ...variant, label: "Scarlet", version: 5 };
  const { data, stub } = renderEditScreen(doc, {
    query: { tab: "shop.variants" },
    answers: {
      shop_variant_list: () =>
        Promise.resolve({ items: [variant], total: 1, page: 1, per_page: 20 }),
      shop_variant_get: () => Promise.resolve(theirs),
      shop_variant_update: () =>
        Promise.reject(
          new AdminError("stale_version", 409, "stale", {
            current_version: 5,
            actor: { kind: "user", name: "Eddie Editor" },
            at: "2026-12-01T12:00:00Z",
          }),
        ),
    },
  });
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Actions for HO-RED" }));
  await user.click(await screen.findByRole("menuitem", { name: "Edit" }));
  const dialog = await screen.findByRole("dialog", { name: "Edit variant" });
  await user.click(within(dialog).getByRole("button", { name: "Save" }));
  const conflict = await screen.findByRole("alertdialog", {
    name: "This variant changed while you were editing",
  });
  expect(variantReads(data)).toHaveLength(1);
  await user.click(within(conflict).getByRole("button", { name: "Reload" }));
  await waitFor(() => {
    expect(variantReads(data)).toHaveLength(2);
  });
  expect(within(dialog).getByRole<HTMLInputElement>("textbox", { name: /^Label/ }).value).toBe(
    "Scarlet",
  );
  expect(stub.reloads).toEqual([]);
});

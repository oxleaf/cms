import { createMemoryHistory } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createAppRouter, createQueryClient, screenKey, type ScreenData } from "../app/router";
import { AdminError } from "../data/errors";
import type { ScreenRequest } from "../data/screens";
import { createVersionWatcher } from "../data/version";
import { setMessages } from "../i18n";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import english from "../i18n/locales/en.json";
import dutch from "../i18n/locales/nl.json";
import resourcesSnapshot from "../../tests/fixtures/resources.gen.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import {
  column,
  control,
  describe as description,
  field,
  form,
  resource,
  ResourceProviders,
  sessionOf,
  success,
  table,
  text,
} from "../../tests/stubs/resource";
import { createRouterStub } from "../../tests/stubs/router";
import { initialValues, inputOf } from "./fields";
import type { ResourceDescription, ResourceJson, TableJson } from "./types";
import Detail from "../routes/resource.detail";
import Form from "../routes/resource.form";
import Index from "../routes/resource.index";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setMessages("en", english);
});

/** The `shop.variants` table of the fixture extension, written out for these checks. */
function variants(extra: Partial<TableJson> = {}): ResourceJson {
  return resource({
    handle: "shop.variants",
    namespace: "shop",
    label: text("Variants"),
    singular: text("Variant"),
    paths: { index: "/shop/variants", create: null, detail: "/shop/variants/{id}" },
    title: "sku",
    index: table("shop_variant_list", {
      search: { label: text("Search variants") },
      columns: [
        column("text", "sku", "SKU", { sort: "sku", link: "detail" }),
        column("number", "price", "Price", { sort: "price" }),
      ],
      filters: [
        {
          kind: "radio",
          key: "active",
          input: "active",
          type: "boolean",
          label: text("Status"),
          options: {
            fixed: [
              ["", text("All")],
              ["true", text("Active")],
              ["false", text("Inactive")],
            ],
          },
        },
      ],
      sort: { keys: ["sku", "price"], default: "sku" },
      header_controls: [
        control("create", "", { label: { key: "list.add", args: { type: { singular: true } } } }),
      ],
      empty: text("No variants yet."),
      filtered_empty: text("No variants match these filters."),
      caption: text("Variants"),
      ...extra,
    }),
    create: form("shop_variant_create", [field("text", "sku", "SKU", { required: true })], {
      title: text("Add variant"),
    }),
  });
}

function renderIndex(
  item: ResourceJson,
  rows: unknown,
  options: {
    query?: Record<string, string>;
    params?: Record<string, string>;
    answers?: Record<string, Answer>;
    descriptionExtra?: Partial<ResourceDescription>;
    session?: ReturnType<typeof sessionOf>;
    data?: Record<string, unknown>;
  } = {},
) {
  const router = createRouterStub({
    screen: "resource.index",
    view: "resource.index",
    params: options.params ?? { namespace: item.namespace ?? "", resource: "x" },
    query: options.query ?? {},
  });
  const data = createDataStub(options.answers ?? {});
  const view = render(
    <ResourceProviders
      data={data}
      router={router.router}
      description={description([item], options.descriptionExtra)}
      {...(options.session === undefined ? {} : { session: options.session })}
    >
      <main>
        <Index props={{ resource: item.handle, data: { rows, ...options.data } }} />
      </main>
    </ResourceProviders>,
  );
  return { router, data, view };
}

const EMPTY = { items: [], total: 0, page: 1, per_page: 50 };

function page(items: Record<string, unknown>[]) {
  return { items, total: items.length, page: 1, per_page: 50 };
}

function bodyRows(): HTMLTableRowElement[] {
  return Array.from(document.querySelectorAll<HTMLTableRowElement>("tbody tr"));
}

test("AC-AVIEW-04 the empty and the filtered empty table", async () => {
  const first = renderIndex(variants(), EMPTY);
  expect(screen.getByText("No variants yet.")).toBeTruthy();
  expect(document.querySelector("table")).toBeNull();
  expect(screen.getByRole("button", { name: "Add variant" })).toBeTruthy();
  first.view.unmount();

  const second = renderIndex(variants(), EMPTY, { query: { q: "zzz", page: "2", active: "true" } });
  expect(screen.getByText("No variants match these filters.")).toBeTruthy();
  await userEvent.setup().click(screen.getByRole("button", { name: "Clear filters" }));
  const last = second.router.navigations.at(-1);
  expect(last?.opts).toEqual({ replace: true });
  const url = new URL(last?.to ?? "", "http://admin.test");
  expect(url.pathname).toBe("/admin/shop/variants");
  expect(url.searchParams.has("q")).toBe(false);
  expect(url.searchParams.has("page")).toBe(false);
  expect(url.searchParams.has("active")).toBe(false);
});

test("AC-AVIEW-05 badge, template with fallback and null text", () => {
  const item = resource({
    index: table("kit_item_list", {
      columns: [
        column("badge", "active", "Status", {
          tones: {
            true: { tone: "success", text: text("Active") },
            false: { tone: "neutral", text: text("Inactive") },
          },
        }),
        column("template", null, "To", {
          template: "{leaf.title} ({leaf.path})",
          fallback: "{to.url}",
        }),
        column("datetime", "last", "Last", { null_text: text("Never") }),
      ],
    }),
  });
  renderIndex(
    item,
    page([
      {
        id: "a",
        active: true,
        leaf: { title: "About us", path: "/about" },
        to: { leaf: "x" },
        last: null,
      },
      { id: "b", active: false, leaf: null, to: { url: "/contact" }, last: "2026-11-27T07:15:00Z" },
    ]),
  );
  const [first, second] = bodyRows().map((row) => Array.from(row.querySelectorAll("td")));
  expect(first?.[0]?.textContent).toBe("Active");
  expect(first?.[0]?.querySelector("[data-tone]")?.getAttribute("data-tone")).toBe("success");
  expect(first?.[1]?.textContent).toBe("About us (/about)");
  expect(first?.[2]?.textContent).toBe("Never");
  expect(second?.[0]?.textContent).toBe("Inactive");
  expect(second?.[0]?.querySelector("[data-tone]")?.getAttribute("data-tone")).toBe("neutral");
  expect(second?.[1]?.textContent).toBe("/contact");
  expect(second?.[2]?.textContent).toBe("27 Nov 2026, 08:15");
});

test("AC-AVIEW-06 days until an instant", () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-12-02T12:00:00Z"));
  const item = resource({
    index: table("kit_item_list", { columns: [column("days_until", "at", "Purged in")] }),
  });
  renderIndex(
    item,
    page([
      { id: "a", at: "2026-12-12T12:00:00Z" },
      { id: "b", at: "2026-12-03T13:00:00Z" },
      { id: "c", at: "2026-12-03T11:00:00Z" },
    ]),
  );
  expect(bodyRows().map((row) => row.textContent)).toEqual(["10 days", "1 day", "less than a day"]);
});

test("AC-AVIEW-07 an actor column names users and agent tokens", () => {
  const item = resource({
    index: table("kit_item_list", { columns: [column("actor", "actor", "Actor")] }),
  });
  renderIndex(
    item,
    page([
      { id: "a", actor: { kind: "user", name: "Ada Admin" } },
      { id: "b", actor: { kind: "token", name: "Paula Publisher", token_name: "Content agent" } },
    ]),
  );
  const [user, token] = bodyRows();
  expect(user?.textContent).toBe("Ada Admin");
  expect(token?.textContent).toContain("Content agent (Paula Publisher)");
  expect(token?.querySelector("[aria-hidden='true']")).not.toBeNull();
  expect(token?.textContent).toContain("Agent");
});

test("AC-AVIEW-09 texts are text, never markup", () => {
  const value = '<img src=x onerror="window.__x=1">';
  const item = resource({
    index: table("kit_item_list", {
      columns: [column("text", "name", "SKU", { header: text("<b>SKU</b>") })],
    }),
  });
  renderIndex(item, page([{ id: "a", name: value }]));
  const element = document.querySelector("table");
  expect(element?.querySelector("img")).toBeNull();
  expect(element?.querySelector("b")).toBeNull();
  expect(bodyRows()[0]?.textContent).toBe(value);
  expect(element?.querySelector("th")?.textContent).toBe("<b>SKU</b>");
  expect((window as unknown as Record<string, unknown>)["__x"]).toBeUndefined();
});

test("AC-AVIEW-10 radio and date filters keep instants in the URL", async () => {
  const item = resource({
    index: table("kit_item_list", {
      columns: [column("text", "name", "Name")],
      filters: [
        {
          kind: "radio",
          key: "active",
          input: "active",
          type: "boolean",
          label: text("Status"),
          options: {
            fixed: [
              ["", text("All")],
              ["true", text("Active")],
              ["false", text("Inactive")],
            ],
          },
        },
        {
          kind: "date_from",
          key: "from",
          input: "from",
          type: "string",
          label: text("From"),
          options: null,
        },
        {
          kind: "date_to",
          key: "to",
          input: "to",
          type: "string",
          label: text("To"),
          options: null,
        },
      ],
    }),
  });
  const { router, view } = renderIndex(item, page([{ id: "a", name: "A" }]), {
    query: { page: "3" },
  });
  await userEvent.setup().click(screen.getByRole("radio", { name: "Active" }));
  fireEvent.change(screen.getByLabelText("From"), { target: { value: "2026-11-27" } });
  fireEvent.change(screen.getByLabelText("To"), { target: { value: "2026-11-28" } });

  expect(router.navigations).toHaveLength(3);
  for (const navigation of router.navigations) expect(navigation.opts).toEqual({ replace: true });
  const url = new URL(router.navigations.at(-1)?.to ?? "", "http://admin.test");
  expect(url.searchParams.get("active")).toBe("true");
  expect(url.searchParams.get("from")).toBe("2026-11-26T23:00:00Z");
  expect(url.searchParams.get("to")).toBe("2026-11-28T23:00:00Z");
  expect(url.searchParams.has("page")).toBe(false);
  view.unmount();

  renderIndex(item, page([{ id: "a", name: "A" }]), {
    query: Object.fromEntries(url.searchParams.entries()),
  });
  expect(screen.getByLabelText<HTMLInputElement>("To").value).toBe("2026-11-28");
});

test("AC-AVIEW-11 a combobox filter queries its read after 250 ms", async () => {
  const items = [
    { leaf: "l1", title: "Hello Oxleaf" },
    { leaf: "l2", title: "Help" },
  ];
  const item = resource({
    index: table("kit_item_list", {
      columns: [column("text", "name", "Name")],
      filters: [
        {
          kind: "combobox",
          key: "leaf",
          input: "leaf",
          type: "string",
          label: text("Leaf"),
          options: {
            read: {
              name: "leaf_search",
              input: { scope: { value: "picker" } },
              value: "leaf",
              label: "title",
            },
          },
        },
      ],
    }),
  });
  const { data } = renderIndex(item, page([{ id: "a", name: "A" }]), {
    answers: { leaf_search: () => Promise.resolve({ items }) },
  });
  const input = screen.getByRole("combobox", { name: "Leaf" });
  await userEvent.click(input);
  const clock = vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const reads = () => data.calls.filter((call) => call.name === "leaf_search");
  const advance = (ms: number) =>
    act(async () => {
      await clock.advanceTimersByTimeAsync(ms);
    });

  fireEvent.change(input, { target: { value: "he" } });
  await advance(PICKER_SEARCH_DEBOUNCE_MS - 1);
  fireEvent.change(input, { target: { value: "hel" } });
  await advance(PICKER_SEARCH_DEBOUNCE_MS - 1);
  expect(reads()).toHaveLength(0);
  await advance(1);
  expect(reads()).toHaveLength(1);
  expect(reads()[0]?.input).toEqual({ scope: "picker", q: "hel" });
  await advance(PICKER_SEARCH_DEBOUNCE_MS);
  expect(reads()).toHaveLength(1);

  clock.useRealTimers();
  await waitFor(() => {
    expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Hello Oxleaf",
      "Help",
    ]);
  });
});

function renderDetail(
  item: ResourceJson,
  record: unknown,
  options: {
    query?: Record<string, string>;
    params?: Record<string, string>;
    answers?: Record<string, Answer>;
    data?: Record<string, unknown>;
    session?: ReturnType<typeof sessionOf>;
    descriptionValue?: ResourceDescription;
  } = {},
) {
  const router = createRouterStub({
    screen: "resource.detail",
    view: "resource.detail",
    params: options.params ?? { namespace: "kit", resource: "items", recordId: "r1" },
    query: options.query ?? {},
  });
  const data = createDataStub(options.answers ?? {});
  const view = render(
    <ResourceProviders
      data={data}
      router={router.router}
      description={options.descriptionValue ?? description([item])}
      {...(options.session === undefined ? {} : { session: options.session })}
    >
      <main>
        <Detail props={{ resource: item.handle, data: { record, ...options.data } }} />
      </main>
    </ResourceProviders>,
  );
  return { router, data, view };
}

test("AC-AVIEW-17 a tab switch replaces the URL and reloads the related tables", async () => {
  const item = resource({
    title: "name",
    detail: {
      read: "kit_item_get",
      key_input: "item",
      header_controls: [],
      badges: [],
      tabs: [
        { handle: "roles", label: text("Roles"), sections: [] },
        { handle: "tokens", label: text("Tokens"), sections: [] },
      ],
      sections: [],
    },
  });
  const { router } = renderDetail(item, { id: "r1", name: "Paula" });
  expect(screen.getByRole("tab", { name: "Roles" }).getAttribute("aria-selected")).toBe("true");
  await userEvent.setup().click(screen.getByRole("tab", { name: "Tokens" }));
  await waitFor(() => {
    expect(router.reloads).toEqual([["related"]]);
  });
  expect(router.navigations).toHaveLength(1);
  expect(router.navigations[0]?.opts).toEqual({ replace: true });
  expect(
    new URL(router.navigations[0]?.to ?? "", "http://admin.test").searchParams.get("tab"),
  ).toBe("tokens");
});

test("a tab switch with the app's router keeps the record and the options of the detail", async () => {
  const item = resource({
    title: "name",
    detail: {
      read: "kit_item_get",
      key_input: "item",
      header_controls: [],
      badges: [],
      tabs: [
        { handle: "roles", label: text("Roles"), sections: [] },
        { handle: "tokens", label: text("Tokens"), sections: [] },
      ],
      sections: [],
    },
  });
  const record = { id: "r1", name: "Paula" };
  const options = { roles: { items: [{ handle: "editor" }] } };
  const params = { namespace: "kit", resource: "items", recordId: "r1" };
  const requests: ScreenRequest[] = [];
  const queryClient = createQueryClient();
  // The loader of admin-resources.md 5.3: `only` selects members of `data`.
  const app = createAppRouter({
    queryClient,
    fetchScreen: (request) => {
      requests.push(request);
      const tokens = { items: [{ id: request.only === undefined ? "loaded" : "reloaded" }] };
      const data: Record<string, unknown> = { record, options, related: { tokens } };
      const only = request.only;
      const answered =
        only === undefined
          ? data
          : Object.fromEntries(Object.entries(data).filter(([key]) => only.includes(key)));
      return Promise.resolve({
        kind: "view",
        view: "resource.detail",
        props: { resource: item.handle, data: answered },
      });
    },
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload: vi.fn() },
    history: createMemoryHistory({ initialEntries: ["/admin/kit/items/r1"] }),
    initial: {
      screen: "resource.detail",
      view: "resource.detail",
      params,
      query: {},
      props: { resource: item.handle, data: { record, options, related: {} } },
    },
  });
  await app.router.load();
  function Shown() {
    return <Detail props={app.adapter.useScreen().props} />;
  }
  render(
    <ResourceProviders router={app.adapter} description={description([item])}>
      <main>
        <Shown />
      </main>
    </ResourceProviders>,
  );
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Paula");

  await userEvent.setup().click(screen.getByRole("tab", { name: "Tokens" }));
  const shownTokens = () =>
    (app.screen().props["data"] as { related?: { tokens?: { items: { id: string }[] } } }).related
      ?.tokens?.items[0]?.id;
  await waitFor(() => {
    expect(shownTokens()).toBe("reloaded");
  });

  expect(requests.map((request) => request.only)).toEqual([undefined, ["related"]]);
  const data = app.screen().props["data"] as Record<string, unknown>;
  expect(data["record"]).toEqual(record);
  expect(data["options"]).toEqual(options);
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Paula");
  expect(screen.getByRole("tab", { name: "Tokens" }).getAttribute("aria-selected")).toBe("true");
  const cached = queryClient.getQueryData<ScreenData>(
    screenKey("resource.detail", params, { tab: "tokens" }),
  );
  expect(cached?.props).toEqual(app.screen().props);
});

function leaf(value: string): [string, { key: string }] {
  return [value, { key: `leafAction.${value}` }];
}

test("AC-AVIEW-18 a checklist and a list of labels", () => {
  const item = resource({
    title: "name",
    detail: {
      read: "role_get",
      key_input: "role",
      header_controls: [],
      badges: [],
      tabs: [],
      sections: [
        {
          kind: "checklist",
          heading: text("Leaf actions"),
          member: "leaf_actions",
          rows: [leaf("view"), leaf("edit"), leaf("publish"), leaf("delete"), leaf("move")],
          yes: text("Allowed"),
          no: text("Not allowed"),
        },
        {
          kind: "list",
          heading: text("Capabilities"),
          member: "capabilities",
          source: "capability",
        },
      ],
    },
  });
  renderDetail(item, {
    name: "Editor",
    leaf_actions: ["view", "edit"],
    capabilities: ["assets.view", "redirects.view"],
  });
  const checklist = screen.getByRole("table", { name: "Leaf actions" });
  const rows = Array.from(checklist.querySelectorAll("tr")).map((row) =>
    Array.from(row.querySelectorAll("th, td")).map((cell) => cell.textContent),
  );
  expect(rows).toEqual([
    ["View", "Allowed"],
    ["Edit", "Allowed"],
    ["Publish", "Not allowed"],
    ["Delete", "Not allowed"],
    ["Move", "Not allowed"],
  ]);
  const list = screen.getByRole("list", { name: "Capabilities" });
  expect(
    within(list)
      .getAllByRole("listitem")
      .map((entry) => entry.textContent),
  ).toEqual(["View assets", "View redirects"]);
});

test("AC-AVIEW-19 a detail without controls renders no control", () => {
  const item = resource({
    title: "name",
    detail: {
      read: "kit_item_get",
      key_input: "item",
      header_controls: [],
      badges: [],
      tabs: [],
      sections: [
        {
          kind: "fields",
          heading: text("Facts"),
          columns: [column("text", "name", "Name"), column("number", "count", "Count")],
        },
        {
          kind: "list",
          heading: text("Capabilities"),
          member: "capabilities",
          source: "capability",
        },
      ],
    },
  });
  renderDetail(item, { name: "Editor", count: 3, capabilities: ["assets.view"] });
  const main = document.querySelector("main");
  expect(main?.textContent).toContain("Editor");
  expect(main?.querySelector("input, select, textarea, button")).toBeNull();
  expect(main?.querySelector("[role='switch'], [role='checkbox'], [role='combobox']")).toBeNull();
});

test("AC-AVIEW-20 a danger confirmation starts on Cancel and dispatches once", async () => {
  const item = resource({
    index: table("kit_item_list", {
      columns: [column("text", "sku", "SKU")],
      row_controls: [
        control("dispatch", "Delete", {
          action: "kit_item_delete",
          input: { item: { row: "id" } },
          confirm: {
            danger: true,
            title: text("Delete {sku}?"),
            text: null,
            confirm: text("Delete"),
          },
          success: success("reload"),
        }),
      ],
    }),
  });
  const { data } = renderIndex(item, page([{ id: "v1", sku: "HO-RED" }]));
  const user = userEvent.setup();
  const opener = screen.getByRole("button", { name: "Delete HO-RED" });
  await user.click(opener);
  const dialog = await screen.findByRole("alertdialog", { name: "Delete HO-RED?" });
  await waitFor(() => {
    expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Cancel" }));
  });
  expect(within(dialog).getByRole("button", { name: "Delete" }).getAttribute("data-danger")).toBe(
    "true",
  );
  await user.keyboard("{Escape}");
  await waitFor(() => {
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });
  await waitFor(() => {
    expect(document.activeElement).toBe(opener);
  });
  expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(0);

  await user.click(opener);
  const again = await screen.findByRole("alertdialog", { name: "Delete HO-RED?" });
  await user.click(within(again).getByRole("button", { name: "Delete" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);
  });
  expect(data.calls.find((call) => call.kind === "dispatch")?.input).toEqual({ item: "v1" });
});

/** Every value of every object store of every IndexedDB database of the page, as JSON. */
async function indexedDbText(): Promise<string> {
  const out: string[] = [];
  for (const info of await indexedDB.databases()) {
    if (info.name === undefined) continue;
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open(info.name ?? "");
      request.addEventListener("success", () => {
        resolve(request.result);
      });
      request.addEventListener("error", () => {
        reject(new Error("open"));
      });
    });
    for (const store of Array.from(db.objectStoreNames)) {
      const values = await new Promise<unknown[]>((resolve) => {
        const request = db.transaction(store).objectStore(store).getAll();
        request.addEventListener("success", () => {
          resolve(request.result as unknown[]);
        });
      });
      out.push(JSON.stringify(values));
    }
    db.close();
  }
  return out.join("\n");
}

test("AC-AVIEW-21 a show-once result is shown in the dialog and kept nowhere", async () => {
  const item = resource({
    handle: "tokens",
    namespace: null,
    label: text("Agent tokens"),
    singular: text("Token"),
    index: table("token_list", {
      columns: [column("text", "name", "Name")],
      header_controls: [
        control("dispatch", "Create token", {
          action: "token_create",
          form: form("token_create", [field("text", "name", "Name", { required: true })], {
            title: text("Create token"),
          }),
          result: {
            text: text("Copy this token now. You won't see it again."),
            member: "secret",
            label: text("Token"),
            copy: text("Copy token"),
            copied: text("Token copied"),
            done: text("Done"),
          },
        }),
      ],
    }),
  });
  // The app's router, so its query client (the admin's only one) holds the screens it loads.
  const { data, requests, queryClient } = await renderWithAppRouter({
    url: "/admin/account/tokens",
    screen: "account.tokens",
    params: {},
    query: {},
    description: description([item]),
    props: () => ({ resource: item.handle, data: { rows: EMPTY } }),
    answers: { token_create: () => Promise.resolve({ secret: "oxl_abc", token: "t1" }) },
  });
  const user = userEvent.setup();
  // After the setup, which puts its own clipboard on `navigator`.
  const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue(undefined);
  await user.click(screen.getByRole("button", { name: "Create token" }));
  const dialog = await screen.findByRole("dialog", { name: "Create token" });
  await user.type(within(dialog).getByRole("textbox", { name: /Name/ }), "Bot");
  await user.click(within(dialog).getByRole("button", { name: "Create" }));
  const secret = await within(dialog).findByRole("textbox", { name: "Token" });
  expect((secret as HTMLInputElement).value).toBe("oxl_abc");
  expect((secret as HTMLInputElement).readOnly).toBe(true);
  await user.click(within(dialog).getByRole("button", { name: "Copy token" }));
  await waitFor(() => {
    expect(writeText).toHaveBeenCalledWith("oxl_abc");
  });
  expect(await screen.findByText("Token copied")).toBeTruthy();
  await user.click(within(dialog).getByRole("button", { name: "Done" }));
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull();
  });
  expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);
  expect(document.body.innerHTML).not.toContain("oxl_abc");
  expect(window.location.href).not.toContain("oxl_abc");
  for (const storage of [localStorage, sessionStorage]) {
    for (let index = 0; index < storage.length; index += 1) {
      expect(storage.getItem(storage.key(index) ?? "") ?? "").not.toContain("oxl_abc");
    }
  }
  expect(await indexedDbText()).not.toContain("oxl_abc");
  const cached = JSON.stringify(
    queryClient
      .getQueryCache()
      .getAll()
      .map((query) => query.state.data),
  );
  // "Done" read the screen again into the cache, and nothing of the result went with it.
  expect(requests).toHaveLength(1);
  expect(cached).toContain("account.tokens");
  expect(cached).not.toContain("oxl_abc");
  const mutations = queryClient
    .getMutationCache()
    .getAll()
    .map((mutation) => mutation.state);
  expect(JSON.stringify(mutations)).not.toContain("oxl_abc");
  writeText.mockRestore();
});

test("AC-AVIEW-23 conditions hide and disable controls", async () => {
  const item = resource({
    handle: "users",
    namespace: null,
    title: "name",
    index: table("user_list", {
      columns: [column("text", "name", "Name")],
      row_controls: [
        control("dispatch", "Resend invitation", {
          action: "invitation_resend",
          visible_when: { eq: [{ row: "status" }, "invited"] },
        }),
        control("dispatch", "Deactivate user", {
          action: "user_deactivate",
          disabled_when: {
            when: { current_user: { row: "id" } },
            reason: text("You can't deactivate your own account."),
          },
        }),
      ],
    }),
  });
  renderIndex(
    item,
    page([
      { id: "u1", name: "Ada", status: "active" },
      { id: "u2", name: "Bea", status: "invited" },
    ]),
    { session: sessionOf("ada", "u1") },
  );
  const [own, other] = bodyRows();
  expect(within(own as HTMLElement).queryByText("Resend invitation")).toBeNull();
  const deactivate = within(own as HTMLElement).getByRole("button", {
    name: "Deactivate user Ada",
  });
  expect(deactivate.getAttribute("aria-disabled")).toBe("true");
  const reason = document.getElementById(deactivate.getAttribute("aria-describedby") ?? "");
  expect(reason?.textContent).toBe("You can't deactivate your own account.");

  await userEvent
    .setup()
    .click(within(other as HTMLElement).getByRole("button", { name: "Actions for Bea" }));
  const items = await screen.findAllByRole("menuitem");
  expect(items.map((entry) => entry.textContent)).toEqual(["Resend invitation", "Deactivate user"]);
  for (const entry of items) expect(entry.getAttribute("aria-disabled")).not.toBe("true");
});

test("AC-AVIEW-24 focus moves to the next row's control, the previous one, then the heading", async () => {
  const item = resource({
    index: table("kit_item_list", {
      columns: [column("text", "name", "Item")],
      row_controls: [
        control("dispatch", "Restore", {
          action: "kit_item_restore",
          input: { item: { row: "id" } },
          success: success("remove_row"),
        }),
      ],
    }),
  });
  renderIndex(
    item,
    page([
      { id: "a", name: "A" },
      { id: "b", name: "B" },
      { id: "c", name: "C" },
    ]),
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "Restore B" }));
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Restore C" }));
  });
  expect(screen.queryByRole("button", { name: "Restore B" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Restore C" }));
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Restore A" }));
  });
  await user.click(screen.getByRole("button", { name: "Restore A" }));
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByRole("heading", { level: 1 }));
  });
});

test("AC-AVIEW-25 several row controls share a menu, one is a button", async () => {
  const edit = control("dispatch", "Edit", { action: "kit_item_update" });
  const remove = control("dispatch", "Delete", { action: "kit_item_delete" });
  const revoke = control("dispatch", "Revoke", { action: "kit_item_revoke" });
  const rows = page([
    { id: "a", name: "Alpha" },
    { id: "b", name: "Beta" },
  ]);
  const first = renderIndex(
    resource({
      index: table("kit_item_list", {
        columns: [column("text", "name", "Name")],
        row_controls: [edit, remove],
      }),
    }),
    rows,
  );
  for (const title of ["Alpha", "Beta"]) {
    expect(screen.getByRole("button", { name: `Actions for ${title}` })).toBeTruthy();
  }
  await userEvent.setup().click(screen.getByRole("button", { name: "Actions for Alpha" }));
  expect((await screen.findAllByRole("menuitem")).map((entry) => entry.textContent)).toEqual([
    "Edit",
    "Delete",
  ]);
  first.view.unmount();

  renderIndex(
    resource({
      index: table("kit_item_list", {
        columns: [column("text", "name", "Name")],
        row_controls: [revoke],
      }),
    }),
    rows,
  );
  expect(screen.getByRole("button", { name: "Revoke Alpha" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Revoke Beta" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Actions for/ })).toBeNull();
});

test("AC-AVIEW-26 a site resource's control follows the site", () => {
  const session = sessionOf("eddie");
  const withBrand: typeof session = {
    ...session,
    access: {
      ...session.access,
      sites: [
        ...session.access.sites,
        {
          site: "brand-b-en",
          site_group: "brand-b",
          leaf_actions: ["view"],
          capabilities: ["redirects.view", "redirects.manage"],
          panels: [],
        },
      ],
    },
  };
  const item = resource({
    handle: "redirects",
    namespace: null,
    scope: "site",
    paths: { index: "/sites/{site}/redirects", create: null, detail: null },
    index: table("redirect_list", {
      columns: [column("text", "from", "From")],
      header_controls: [
        control("dispatch", "New redirect", {
          action: "redirect_create",
          needs: ["capability:redirects.manage"],
        }),
      ],
    }),
  });
  const rows = page([{ id: "r", from: "/a" }]);
  const demo = renderIndex(item, rows, { params: { site: "demo-en" }, session: withBrand });
  expect(screen.queryByRole("button", { name: "New redirect" })).toBeNull();
  demo.view.unmount();
  renderIndex(item, rows, { params: { site: "brand-b-en" }, session: withBrand });
  expect(screen.getByRole("button", { name: "New redirect" })).toBeTruthy();
});

test("AC-AVIEW-27 the error map, then the admin's error toasts", async () => {
  const errors = [
    new AdminError("conflict", 409, "conflict", {
      reason: "slug_taken",
      details: { item: "Old promo", path: "/news/old-promo", site: "English" },
    }),
    new AdminError("permission_denied", 403, "denied"),
    new AdminError("internal", 500, "internal"),
  ];
  const expected = [
    "Old promo can't be restored: another item at this level now uses /news/old-promo on English.",
    english["error.actionDenied"],
    english["error.actionFailed"],
  ];
  for (const [index, error] of errors.entries()) {
    const item = resource({
      index: table("trash_list", {
        columns: [column("text", "label", "Item")],
        row_controls: [
          control("dispatch", "Restore", {
            action: "leaf_restore",
            errors: {
              "conflict:slug_taken": {
                text: "{item} can't be restored: another item at this level now uses {path} on {site}.",
                args: {
                  item: { data: "error.details.item" },
                  path: { data: "error.details.path" },
                  site: { data: "error.details.site" },
                },
              },
            },
          }),
        ],
      }),
    });
    const { view } = renderIndex(item, page([{ id: "x", label: "Old promo" }]), {
      answers: { leaf_restore: () => Promise.reject(error) },
    });
    await userEvent.setup().click(screen.getByRole("button", { name: "Restore Old promo" }));
    const toast = await screen.findByText(expected[index] ?? "");
    expect(toast).toBeTruthy();
    if (index === 2) {
      expect(screen.getByRole("button", { name: "Dismiss" })).toBeTruthy();
    }
    view.unmount();
  }
});

/** The core `redirects` description of the snapshot. */
function redirectsResource(): ResourceJson {
  const found = resourcesSnapshot.resources.find((entry) => entry.handle === "redirects");
  if (found === undefined) throw new Error("resources.gen.json has no redirects");
  return found as unknown as ResourceJson;
}

/** The leaf "About us", a redirect's target. */
const ABOUT = "22222222-2222-4222-8222-222222222222";

/** A redirect of `demo-en` as `redirect_list` lists it. */
function redirectRow(
  id: string,
  from: string,
  to: { leaf: string } | { url: string },
  origin: "manual" | "automatic" = "manual",
): Record<string, unknown> {
  return {
    id,
    site: "demo-en",
    from,
    to,
    type: 301,
    origin,
    leaf: "leaf" in to ? { id: to.leaf, title: "About us", path: "/about", in_trash: false } : null,
    created_at: "2026-12-01T10:00:00Z",
    updated_at: "2026-12-01T10:00:00Z",
  };
}

/** The texts of the table's header cells. */
function headerTexts(): string[] {
  return within(screen.getByRole("table"))
    .getAllByRole("columnheader")
    .map((cell) => cell.textContent);
}

/** The texts of the options of the radio group `name`. */
function radioTexts(name: string): string[] {
  return within(screen.getByRole("radiogroup", { name }))
    .getAllByRole("radio")
    .map((radio) => radio.textContent);
}

/** The view `resource.form` of a resource's create form. */
function renderForm(item: ResourceJson, data: Record<string, unknown> = {}) {
  const router = createRouterStub({ screen: "user.invite", view: "resource.form" });
  return render(
    <ResourceProviders router={router.router} description={description([item])}>
      <main>
        <Form props={{ resource: item.handle, data }} />
      </main>
    </ResourceProviders>,
  );
}

test("AC-AVIEW-30 a column's secondary text from the catalogue shows while its condition holds", () => {
  renderIndex(
    trashDescription(),
    page([
      { ...trashRow("Services"), child_count: 2 },
      { ...trashRow("About us"), child_count: 1 },
      { ...trashRow("Hero"), child_count: 0 },
    ]),
    { data: { trash_total: 3 } },
  );
  const [services, about, hero] = bodyRows().map((row) => row.cells[0]);
  expect(within(services as HTMLElement).getByText("and 2 child items")).toBeTruthy();
  expect(within(about as HTMLElement).getByText("and 1 child item")).toBeTruthy();
  expect(hero?.textContent).toBe("Hero");
});

test("AC-AVIEW-31 a form's own title heads its page, and its error map names a refusal", async () => {
  const users = usersResource();
  const invite = renderForm(users, { options: { roles: ROLES } });
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Invite user");
  invite.unmount();
  const untitled = resource({
    create: form("kit_item_create", [field("text", "name", "Name")], {
      layout: "page",
      title: null,
    }),
  });
  const add = renderForm(untitled);
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Add item");
  add.unmount();

  const ada = {
    id: "u-ada",
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    status: "active",
    admin_language: "en",
    assignments: [
      { id: "a1", role: "administrator", scope: { site_group: "demo" }, panels: "all" },
    ],
    version: 1,
  };
  renderDetail(users, ada, {
    params: { userId: "u-ada" },
    query: { tab: "roles" },
    data: { options: { roles: ROLES } },
    descriptionValue: description([users]),
    answers: {
      user_update: () =>
        Promise.reject(
          new AdminError("conflict", 409, "conflict", { reason: "last_administrator" }),
        ),
    },
  });
  const user = userEvent.setup();
  await user.selectOptions(screen.getByRole("combobox", { name: "Role" }), "editor");
  await user.click(screen.getByRole("button", { name: "Save" }));
  expect(await screen.findByText("At least one administrator is required.")).toBeTruthy();
});

test("AC-AVIEW-32 the row controls' column needs a permission of one of its controls", () => {
  const redirects = redirectsResource();
  const rows = page([
    redirectRow("r1", "/old-contact", { url: "/contact" }),
    redirectRow("r2", "/old-team", { url: "/team" }, "automatic"),
  ]);
  const columns = ["From", "To", "Type", "Origin", "Created"];
  // Eddie views the redirects of demo-en but may not manage them.
  const eddie = renderIndex(redirects, rows, {
    params: { site: "demo-en" },
    session: sessionOf("eddie"),
  });
  expect(headerTexts()).toEqual(columns);
  expect(bodyRows().map((row) => row.querySelectorAll("td").length)).toEqual([5, 5]);
  expect(screen.queryAllByRole("button")).toHaveLength(0);
  eddie.view.unmount();

  renderIndex(redirects, rows, { params: { site: "demo-en" }, session: sessionOf("ada") });
  expect(headerTexts()).toEqual([...columns, "Actions"]);
  expect(screen.getByRole("button", { name: "Actions for /old-contact" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Delete /old-team" })).toBeTruthy();
});

test("AC-AVIEW-33 a select or radio filter without an all option gets one, named by its source", async () => {
  const trash = renderIndex(trashDescription(), page([trashRow("Hero")]), {
    data: { trash_total: 1 },
  });
  // Options that start with an all option keep it as it is.
  expect(radioTexts("Show")).toEqual(["All", "Content", "Assets"]);
  await userEvent.setup().click(screen.getByRole("combobox", { name: "Site group" }));
  const listbox = await screen.findByRole("listbox");
  expect(
    within(listbox)
      .getAllByRole("option")
      .map((option) => option.textContent),
  ).toEqual(["All site groups", "Oxleaf Demo", "Brand B"]);
  trash.view.unmount();

  const item = resource({
    index: table("kit_item_list", {
      columns: [column("text", "name", "Name")],
      filters: [
        {
          kind: "radio",
          key: "origin",
          input: "origin",
          type: "string",
          label: text("Origin"),
          options: { enum: "redirect.origin", values: ["automatic", "manual"] },
        },
      ],
    }),
  });
  renderIndex(item, page([{ id: "a", name: "A" }]));
  expect(radioTexts("Origin")).toEqual(["All", "Automatic", "Manual"]);
});

test("AC-AVIEW-34 a link field of a resource form holds the target alone", () => {
  const to = field("link", "to", "To", { link_types: ["page", "url"], url_accepts_path: true });
  const cases: [unknown, unknown][] = [
    [{ leaf: ABOUT }, { type: "page", leaf: ABOUT }],
    [{ url: "/contact" }, { type: "url", url: "/contact", new_tab: false }],
    [null, null],
  ];
  for (const [stored, held] of cases) {
    const values = initialValues([to], { to: stored });
    expect(values).toEqual({ to: held });
    expect(inputOf([to], values)).toEqual({ to: stored });
  }
});

test("discarding a changed form opened from a row menu returns focus to the menu button", async () => {
  renderIndex(redirectsResource(), page([redirectRow("r1", "/old-contact", { url: "/contact" })]), {
    params: { site: "demo-en" },
  });
  const user = userEvent.setup();
  const menu = screen.getByRole("button", { name: "Actions for /old-contact" });
  await user.click(menu);
  await user.click(await screen.findByRole("menuitem", { name: "Edit" }));
  const dialog = await screen.findByRole("dialog", { name: "Edit redirect" });
  await user.type(within(dialog).getByRole("textbox", { name: "URL" }), "-us");
  await user.keyboard("{Escape}");
  const ask = await screen.findByRole("alertdialog", { name: "Discard changes?" });
  await user.click(within(ask).getByRole("button", { name: "Discard" }));
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(menu);
  });
});

test("AC-AVIEW-35 Edit on a manual redirect starts from its target and sends the target alone", async () => {
  const { data, router } = renderIndex(
    redirectsResource(),
    page([
      redirectRow("r1", "/old-contact", { url: "/contact" }),
      redirectRow("r2", "/old-about", { leaf: ABOUT }),
    ]),
    { params: { site: "demo-en" } },
  );
  const user = userEvent.setup();
  const dispatched = () => data.calls.filter((call) => call.kind === "dispatch");
  const edit = async (from: string) => {
    await user.click(screen.getByRole("button", { name: `Actions for ${from}` }));
    await user.click(await screen.findByRole("menuitem", { name: "Edit" }));
    const dialog = await screen.findByRole("dialog", { name: "Edit redirect" });
    // Only a target: no link text, no page anchor, no new tab.
    for (const name of ["Link text", "Page anchor or query (optional)"]) {
      expect(within(dialog).queryByRole("textbox", { name })).toBeNull();
    }
    expect(within(dialog).queryByRole("checkbox", { name: "Open in a new tab" })).toBeNull();
    return dialog;
  };
  const save = async (dialog: HTMLElement, count: number) => {
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(dispatched()).toHaveLength(count);
    expect(router.reloads).toHaveLength(count);
  };

  const contact = await edit("/old-contact");
  expect(within(contact).getByRole("radio", { name: "URL" }).getAttribute("aria-checked")).toBe(
    "true",
  );
  const url = within(contact).getByRole<HTMLInputElement>("textbox", { name: "URL" });
  expect(url.value).toBe("/contact");
  await user.clear(url);
  await user.type(url, "/kontakt");
  await save(contact, 1);
  expect(dispatched()[0]).toMatchObject({
    name: "redirect_update",
    input: { redirect: "r1", from: "/old-contact", to: { url: "/kontakt" }, type: 301 },
  });

  const about = await edit("/old-about");
  expect(within(about).getByRole("radio", { name: "Page" }).getAttribute("aria-checked")).toBe(
    "true",
  );
  await save(about, 2);
  expect(dispatched()[1]?.input).toEqual({
    redirect: "r2",
    from: "/old-about",
    to: { leaf: ABOUT },
    type: 301,
  });
});

test("AC-AVIEW-28 unknown nodes render a text and make no request", () => {
  const fetchSpy = vi.spyOn(window, "fetch");
  const item = resource({
    title: "name",
    index: table("kit_item_list", {
      columns: [
        column("chart", "values", "Chart"),
        column("widget", "where", "Where", { widget: "map" }),
      ],
    }),
    detail: {
      read: "kit_item_get",
      key_input: "item",
      header_controls: [],
      badges: [],
      tabs: [],
      sections: [{ kind: "html" }],
    },
  });
  const index = renderIndex(item, page([{ id: "a", name: "A", values: [1], where: "x" }]));
  const unsupported = english["resource.unsupported"];
  const cells = Array.from(document.querySelectorAll("tbody td")).map((cell) => cell.textContent);
  expect(cells).toEqual([unsupported, unsupported]);
  index.view.unmount();
  renderDetail(item, { id: "a", name: "A" });
  expect(document.querySelector("main")?.textContent).toContain(unsupported);
  expect(fetchSpy).not.toHaveBeenCalled();
  fetchSpy.mockRestore();
});

test("AC-AVIEW-29 an extension actor in English and Dutch", () => {
  const item = resource({
    index: table("audit_list", { columns: [column("actor", "actor", "Actor")] }),
  });
  const rows = page([
    { id: "a", actor: { kind: "extension", namespace: "kit" } },
    { id: "b", actor: { kind: "extension", namespace: "gone" } },
  ]);
  const extensions = { extensions: [{ namespace: "kit", label: text("Kit") }] };
  const first = renderIndex(item, rows, { descriptionExtra: extensions });
  expect(bodyRows().map((row) => row.textContent)).toEqual(["Kit (system)", "gone (system)"]);
  first.view.unmount();
  act(() => {
    setMessages("nl", dutch);
  });
  renderIndex(item, rows, { descriptionExtra: extensions });
  expect(bodyRows().map((row) => row.textContent)).toEqual(["Kit (systeem)", "gone (systeem)"]);
});

/** The core description `users` of `resources.gen.json`. */
function usersResource(): ResourceJson {
  const snapshot = resourcesSnapshot as unknown as ResourceDescription;
  const users = snapshot.resources.find((entry) => entry.handle === "users");
  if (users === undefined) throw new Error("resources.gen.json has no users");
  return users;
}

const ROLES = {
  items: [
    { handle: "administrator", label: "Administrator", description: null, user_count: 1 },
    { handle: "publisher", label: "Publisher", description: null, user_count: 2 },
    { handle: "editor", label: "Editor", description: null, user_count: 4 },
    { handle: "translator", label: "Translator", description: null, user_count: 1 },
    { handle: "viewer", label: "Viewer", description: null, user_count: 1 },
  ],
};

test("AC-ASTATE-22 the user form's conflict offers Reload and Cancel, and Reload takes their version", async () => {
  const paula = {
    id: "u-paula",
    name: "Paula Publisher",
    email: "paula@oxleaf.test",
    status: "active",
    admin_language: "en",
    assignments: [{ id: "a1", role: "publisher", scope: { site_group: "demo" }, panels: "all" }],
    version: 2,
  };
  const theirs = { ...paula, name: "Paula P.", version: 3 };
  const users = usersResource();
  const { data } = renderDetail(users, paula, {
    params: { userId: "u-paula" },
    query: { tab: "roles" },
    data: { options: { roles: ROLES } },
    descriptionValue: description([users]),
    answers: {
      user_update: () =>
        Promise.reject(
          new AdminError("stale_version", 409, "stale", {
            current_version: 3,
            actor: { kind: "user", name: "Eddie Editor" },
            at: "2026-12-01T12:00:00Z",
          }),
        ),
      user_get: () => Promise.resolve(theirs),
    },
  });
  const user = userEvent.setup();
  const role = screen.getByRole<HTMLSelectElement>("combobox", { name: "Role" });
  expect(role.value).toBe("publisher");
  await user.selectOptions(role, "editor");
  await user.click(screen.getByRole("button", { name: "Save" }));
  const dialog = await screen.findByRole("alertdialog", {
    name: "This user changed while you were editing",
  });
  expect(
    within(dialog)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Reload", "Cancel"]);
  await user.click(within(dialog).getByRole("button", { name: "Reload" }));
  await waitFor(() => {
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: /Name/ }).value).toBe("Paula P.");
  });
  expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Role" }).value).toBe("publisher");
  expect(document.querySelector("form")?.getAttribute("data-dirty")).toBe("false");
  expect(data.calls.filter((call) => call.name === "user_update")).toHaveLength(1);
  expect(data.calls.filter((call) => call.name === "user_get")).toHaveLength(1);
  expect(data.calls.find((call) => call.name === "user_get")?.input).toEqual({ user: "u-paula" });
});

/** Paula's roles, with a `show` that hands the screen a newer record, as a reload does. */
function renderPaulasRoles() {
  const paula = {
    id: "u-paula",
    name: "Paula Publisher",
    email: "paula@oxleaf.test",
    status: "active",
    admin_language: "en",
    assignments: [{ id: "a1", role: "publisher", scope: { site_group: "demo" }, panels: "all" }],
    version: 2,
  };
  const users = usersResource();
  const router = createRouterStub({
    screen: "resource.detail",
    view: "resource.detail",
    params: { userId: "u-paula" },
    query: { tab: "roles" },
  });
  const data = createDataStub({ user_update: () => Promise.resolve({ user: "u-paula" }) });
  const ui = (record: unknown) => (
    <ResourceProviders data={data} router={router.router} description={description([users])}>
      <main>
        <Detail
          props={{
            resource: users.handle,
            data: { record, options: { roles: ROLES }, related: {} },
          }}
        />
      </main>
    </ResourceProviders>
  );
  const view = render(ui(paula));
  return {
    paula,
    show: (record: unknown) => {
      view.rerender(ui(record));
    },
    sentVersions: () =>
      data.calls
        .filter((call) => call.name === "user_update")
        .map((call) => (call.input as { base_version: number }).base_version),
  };
}

const roleSelect = () => screen.getByRole<HTMLSelectElement>("combobox", { name: "Role" });

test("a form with edits keeps the version it started from when the record is read again", async () => {
  const { paula, show, sentVersions } = renderPaulasRoles();
  const user = userEvent.setup();
  await user.selectOptions(roleSelect(), "editor");

  // Someone else saved the user; another control of the screen then read the record again.
  show({ ...paula, name: "Paula P.", version: 3 });
  expect(roleSelect().value).toBe("editor");
  await user.click(screen.getByRole("button", { name: "Save" }));

  // The server can see that the edits are based on the older version.
  await waitFor(() => {
    expect(sentVersions()).toEqual([2]);
  });
});

test("a form without edits takes in the record that is read again", async () => {
  const { paula, show, sentVersions } = renderPaulasRoles();
  const user = userEvent.setup();
  show({ ...paula, assignments: [{ ...paula.assignments[0], role: "editor" }], version: 3 });
  await waitFor(() => {
    expect(roleSelect().value).toBe("editor");
  });

  await user.selectOptions(roleSelect(), "publisher");
  await user.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => {
    expect(sentVersions()).toEqual([3]);
  });
});

test("a second save goes on from the version of the first, whenever its record arrives", async () => {
  const { paula, show, sentVersions } = renderPaulasRoles();
  const user = userEvent.setup();
  await user.selectOptions(roleSelect(), "editor");
  await user.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => {
    expect(sentVersions()).toEqual([2]);
  });

  // The user goes on typing before the saved record is on the screen.
  const name = screen.getByRole<HTMLInputElement>("textbox", { name: /Name/ });
  await user.type(name, "!");
  show({ ...paula, assignments: [{ ...paula.assignments[0], role: "editor" }], version: 3 });
  expect(name.value).toBe("Paula Publisher!");
  await user.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => {
    expect(sentVersions()).toEqual([2, 3]);
  });
});

/** The core `trash` description of the snapshot. */
function trashDescription(): ResourceJson {
  const found = resourcesSnapshot.resources.find((entry) => entry.handle === "trash");
  if (found === undefined) throw new Error("no trash");
  return found as unknown as ResourceJson;
}

/** A leaf in the trash; `parent` names the trashed parent that blocks its restore. */
function trashRow(label: string, parent: string | null = null): Record<string, unknown> {
  return {
    id: label.toLowerCase(),
    kind: "leaf",
    label,
    content_type: "page",
    site_group: "demo",
    trashed_by: { kind: "user", name: "Ada Admin" },
    trashed_at: "2026-12-01T10:00:00Z",
    purge_at: "2026-12-31T10:00:00Z",
    blocked_by: parent === null ? null : { kind: "leaf", id: parent.toLowerCase(), label: parent },
  };
}

/**
 * A screen shown by the app's router over a fake server: `props(query)` answers every load and
 * reload of the screen, and `requests` records them.
 */
async function renderWithAppRouter(options: {
  url: string;
  screen: ScreenData["screen"];
  params: Record<string, string>;
  query: Record<string, string>;
  description: ResourceDescription;
  props: (query: Record<string, string>) => Record<string, unknown>;
  answers: Record<string, Answer>;
  reloadAfterActions?: boolean;
}) {
  const requests: ScreenRequest[] = [];
  const queryClient = createQueryClient();
  const app = createAppRouter({
    queryClient,
    fetchScreen: (request) => {
      requests.push(request);
      return Promise.resolve({
        kind: "view",
        view: "resource.index",
        props: options.props(request.query),
      });
    },
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload: vi.fn() },
    history: createMemoryHistory({ initialEntries: [options.url] }),
    initial: {
      screen: options.screen,
      view: "resource.index",
      params: options.params,
      query: options.query,
      props: options.props(options.query),
    },
  });
  await app.router.load();
  const data = createDataStub(options.answers);
  // As in the app, for a test that asks: the screen reloads after every action.
  if (options.reloadAfterActions === true) data.afterDispatch = app.afterDispatch;
  function Shown() {
    return <Index props={app.adapter.useScreen().props} />;
  }
  render(
    <ResourceProviders data={data} router={app.adapter} description={options.description}>
      <main>
        <Shown />
      </main>
    </ResourceProviders>,
  );
  return { app, data, requests, queryClient };
}

test("AC-AVIEW-21 every way out of a show-once result reloads once and keeps the value nowhere", async () => {
  const item = resource({
    handle: "kit.tokens",
    label: text("Agent tokens"),
    singular: text("Token"),
    paths: { index: "/kit/tokens", create: null, detail: null },
    index: table("kit_token_list", {
      columns: [column("text", "name", "Name")],
      header_controls: [
        control("dispatch", "Create token", {
          action: "kit_token_create",
          form: form("kit_token_create", [field("text", "name", "Name", { required: true })], {
            title: text("Create token"),
          }),
          result: {
            text: text("Copy this token now. You won't see it again."),
            member: "secret",
            label: text("Token"),
            copy: text("Copy token"),
            copied: text("Token copied"),
            done: text("Done"),
          },
        }),
      ],
    }),
  });
  for (const way of ["Done", "Escape", "outside", "Cancel"] as const) {
    const names: string[] = [];
    const { app, data, requests, queryClient } = await renderWithAppRouter({
      url: "/admin/kit/tokens",
      screen: "resource.index",
      params: { namespace: "kit", resource: "tokens" },
      query: {},
      description: description([item]),
      props: () => ({
        resource: item.handle,
        data: {
          rows: {
            items: names.map((name, index) => ({ id: `t${String(index)}`, name })),
            total: names.length,
            page: 1,
            per_page: 50,
          },
        },
      }),
      answers: {
        kit_token_create: (input) => {
          names.push((input as { name: string }).name);
          return Promise.resolve({ secret: "oxl_abc", token: "t1" });
        },
      },
    });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Create token" }));
    const dialog = await screen.findByRole("dialog", { name: "Create token" });
    if (way === "Cancel") {
      // Before the creation: nothing was dispatched, so nothing follows.
      await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).toBeNull();
      });
      expect(requests).toHaveLength(0);
      expect(data.calls).toHaveLength(0);
      cleanup();
      continue;
    }
    await user.type(within(dialog).getByRole("textbox", { name: /Name/ }), "Bot");
    await user.click(within(dialog).getByRole("button", { name: "Create" }));
    const secret = await within(dialog).findByRole("textbox", { name: "Token" });
    expect((secret as HTMLInputElement).value).toBe("oxl_abc");
    expect(requests).toHaveLength(0);

    if (way === "Done") await user.click(within(dialog).getByRole("button", { name: "Done" }));
    else if (way === "Escape") await user.keyboard("{Escape}");
    else await user.click(document.body);
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    // The success step ran once: the list was read again and shows the new token.
    expect(await screen.findByRole("cell", { name: "Bot" })).toBeTruthy();
    expect(requests).toHaveLength(1);
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);

    expect(document.body.innerHTML, way).not.toContain("oxl_abc");
    expect(window.location.href).not.toContain("oxl_abc");
    expect(app.router.history.location.href).not.toContain("oxl_abc");
    for (const storage of [localStorage, sessionStorage]) {
      for (let index = 0; index < storage.length; index += 1) {
        expect(storage.getItem(storage.key(index) ?? "") ?? "").not.toContain("oxl_abc");
      }
    }
    expect(await indexedDbText()).not.toContain("oxl_abc");
    const cached = queryClient
      .getQueryCache()
      .getAll()
      .map((query) => query.state.data);
    expect(JSON.stringify(cached)).toContain("Bot");
    expect(JSON.stringify(cached)).not.toContain("oxl_abc");
    const mutations = queryClient
      .getMutationCache()
      .getAll()
      .map((mutation) => mutation.state);
    expect(JSON.stringify(mutations)).not.toContain("oxl_abc");
    cleanup();
  }
});

/** The accessible description of the disabled button `name`. */
function reasonOf(name: string): string | null | undefined {
  const button = screen.getByRole("button", { name });
  expect(button.getAttribute("aria-disabled")).toBe("true");
  return document.getElementById(button.getAttribute("aria-describedby") ?? "")?.textContent;
}

/** The "Restore" button of the trash row `title`. */
function restoreButton(title: string): HTMLElement {
  return screen.getByRole("button", { name: `Restore ${title}` });
}

test("AC-AVIEW-23 each disabled row control describes its own row, also after a reorder", () => {
  const trash = trashDescription();
  const router = createRouterStub({ screen: "trash", view: "resource.index" });
  const hero = trashRow("Hero", "Services");
  const team = trashRow("Team", "About us");
  const tree = (items: Record<string, unknown>[]) => (
    <ResourceProviders router={router.router} description={description([trash])}>
      <main>
        <Index props={{ resource: "trash", data: { rows: page(items), trash_total: 2 } }} />
      </main>
    </ResourceProviders>
  );
  const view = render(tree([hero, team]));
  expect(reasonOf("Restore Hero")).toBe("Restore Services first.");
  expect(reasonOf("Restore Team")).toBe("Restore About us first.");

  view.rerender(tree([team, hero]));
  expect(bodyRows().map((row) => row.dataset["key"])).toEqual(["team", "hero"]);
  expect(reasonOf("Restore Hero")).toBe("Restore Services first.");
  expect(reasonOf("Restore Team")).toBe("Restore About us first.");
});

test("AC-AVIEW-24 after a restore the rows are read again: range, total, an emptied page, an empty trash", async () => {
  let trashed = ["T1", "T2", "T3", "T4"];
  const perPage = 2;
  const { app, requests } = await renderWithAppRouter({
    url: "/admin/trash?kind=leaf&page=2",
    screen: "trash",
    params: {},
    query: { kind: "leaf", page: "2" },
    description: description([trashDescription()]),
    props: (query) => {
      const at = Number(query["page"] ?? "1");
      return {
        resource: "trash",
        data: {
          rows: {
            items: trashed.slice((at - 1) * perPage, at * perPage).map((label) => trashRow(label)),
            total: trashed.length,
            page: at,
            per_page: perPage,
          },
          trash_total: trashed.length,
        },
      };
    },
    reloadAfterActions: true,
    answers: {
      leaf_restore: (input) => {
        const id = (input as { leaf: string }).leaf;
        trashed = trashed.filter((label) => label.toLowerCase() !== id);
        return Promise.resolve({ leaf: id });
      },
    },
  });
  const user = userEvent.setup();
  expect(screen.getByText("3–4 of 4")).toBeTruthy();

  // A row of a page that keeps rows: focus moves to the next row; the page is read again.
  await user.click(restoreButton("T3"));
  await waitFor(() => {
    expect(document.activeElement).toBe(restoreButton("T4"));
  });
  expect(await screen.findByText("3–3 of 3")).toBeTruthy();
  expect(requests.at(-1)?.query).toEqual({ kind: "leaf", page: "2" });

  // The last row of page 2: the page before it shows, with the filter kept.
  await user.click(restoreButton("T4"));
  await waitFor(() => {
    expect(bodyRows().map((row) => row.dataset["key"])).toEqual(["t1", "t2"]);
  });
  expect(screen.queryByText("The trash is empty.", { selector: "p" })).toBeNull();
  expect(screen.queryByRole("navigation", { name: "Pagination" })).toBeNull();
  expect(requests.at(-1)?.query).toEqual({ kind: "leaf", page: "1" });
  expect(new URLSearchParams(app.router.history.location.search).get("kind")).toBe("leaf");
  expect(document.activeElement).toBe(screen.getByRole("heading", { level: 1 }));

  await user.click(restoreButton("T1"));
  await waitFor(() => {
    expect(bodyRows().map((row) => row.dataset["key"])).toEqual(["t2"]);
  });
  expect(document.activeElement).toBe(restoreButton("T2"));
  // "Empty trash" counts what is left.
  await user.click(screen.getByRole("button", { name: "Empty trash" }));
  const confirm = await screen.findByRole("alertdialog", { name: "Empty the trash?" });
  expect(confirm.textContent).toContain("1 item is removed permanently");
  await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
  await waitFor(() => {
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  // Without the filter, the last item: the trash is empty.
  await user.click(screen.getByRole("radio", { name: "All" }));
  await waitFor(() => {
    expect(requests.at(-1)?.query).toEqual({});
  });
  await user.click(restoreButton("T2"));
  expect(await screen.findByText("The trash is empty.", { selector: "p" })).toBeTruthy();
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByRole("heading", { level: 1 }));
  });
  const empty = screen.getByRole("button", { name: "Empty trash" });
  expect(empty.getAttribute("aria-disabled")).toBe("true");
});

test("a related table reads as the index loader does, and a failed read offers Try again", async () => {
  const parts = table("kit_part_list", {
    input: { item: { record: "id" } },
    columns: [column("text", "name", "Part")],
    filters: [
      {
        kind: "radio",
        key: "active",
        input: "active",
        type: "boolean",
        label: text("Status"),
        options: {
          fixed: [
            ["", text("All")],
            ["true", text("Active")],
            ["false", text("Inactive")],
          ],
        },
      },
    ],
    sort: { keys: ["name"], default: "name" },
    empty: text("No parts yet."),
    filtered_empty: text("No parts match these filters."),
  });
  const item = resource({
    title: "name",
    detail: {
      read: "kit_item_get",
      key_input: "item",
      header_controls: [],
      badges: [],
      tabs: [],
      sections: [{ kind: "related", name: "parts", heading: text("Parts"), table: parts }],
    },
  });
  let failing = false;
  const { data } = renderDetail(
    item,
    { id: "r1", name: "Paula" },
    {
      data: { related: { parts: { items: [{ id: "p1", name: "Bolt" }], total: 1, page: 1 } } },
      answers: {
        kit_part_list: () =>
          failing
            ? Promise.reject(new AdminError("internal", 500, "boom"))
            : Promise.resolve({ items: [], total: 0, page: 1, per_page: 20 }),
      },
    },
  );
  const reads = () =>
    data.calls.filter((call) => call.name === "kit_part_list").map((call) => call.input);
  expect(screen.getByRole("cell", { name: "Bolt" })).toBeTruthy();
  const user = userEvent.setup();
  await user.click(screen.getByRole("radio", { name: "Inactive" }));
  expect(await screen.findByText("No parts match these filters.")).toBeTruthy();
  expect(reads()).toEqual([{ item: "r1", sort: "name", active: false }]);

  failing = true;
  await user.click(screen.getByRole("radio", { name: "Active" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(screen.queryByText("No parts match these filters.")).toBeNull();
  expect(reads().at(-1)).toEqual({ item: "r1", sort: "name", active: true });
  failing = false;
  await user.click(within(alert).getByRole("button", { name: "Try again" }));
  expect(await screen.findByText("No parts match these filters.")).toBeTruthy();
  expect(reads()).toHaveLength(3);
});

// The views of the fixture extension's resource `shop.variants`, rendered from the descriptions
// that `minijinja oxleaf:admin:contract --resources-only` writes, and the labels extensions supply.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import type { SessionData } from "../data/session";
import { RenderProbeContext } from "../form/Field";
import { setExtensionMessages, setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import extensionSnapshot from "../../tests/fixtures/resources.gen.ext.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import {
  column,
  describe as description,
  resource,
  ResourceProviders,
  sessionOf,
  table,
  text,
} from "../../tests/stubs/resource";
import { createRouterStub } from "../../tests/stubs/router";
import type { ResourceDescription, ResourceJson } from "./types";
import { widgets } from "./widgets";
import Detail from "../routes/resource.detail";
import Index from "../routes/resource.index";

const described = extensionSnapshot as unknown as ResourceDescription;

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setExtensionMessages({});
});

/** `shop.variants` as `resources.gen.ext.json` describes it. */
function shop(): ResourceJson {
  const found = described.resources.find((entry) => entry.handle === "shop.variants");
  if (found === undefined) throw new Error("resources.gen.ext.json has no shop.variants");
  return found;
}

/** `ada` of the UX fixture, who holds the shop's capabilities as the Administrator. */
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

const LEAF = "11111111-1111-4111-8111-111111111111";

const RED = {
  id: "v1",
  leaf: LEAF,
  sku: "HO-RED",
  label: "Red",
  price: 1999,
  active: true,
  version: 4,
  updated_at: "2026-12-01T12:00:00Z",
};

function page(items: Record<string, unknown>[]) {
  return { items, total: items.length, page: 1, per_page: 20 };
}

const THREE = page([
  RED,
  { ...RED, id: "v2", sku: "HO-BLUE", label: "Blue", price: 2499, active: false, version: 1 },
  { ...RED, id: "v3", sku: "HO-REDX", label: "Red XL", price: 999, version: 1 },
]);

function renderIndex(
  item: ResourceJson,
  rows: unknown,
  options: {
    answers?: Record<string, Answer>;
    value?: ResourceDescription;
    probe?: (name: string, component: string) => void;
  } = {},
) {
  const router = createRouterStub({
    screen: "resource.index",
    view: "resource.index",
    params: { namespace: "shop", resource: "variants" },
    query: {},
  });
  const data = createDataStub(options.answers ?? {});
  const view = render(
    <ResourceProviders
      data={data}
      router={router.router}
      description={options.value ?? described}
      session={ada()}
    >
      <RenderProbeContext.Provider value={options.probe ?? null}>
        <main>
          <Index props={{ resource: item.handle, data: { rows } }} />
        </main>
      </RenderProbeContext.Provider>
    </ResourceProviders>,
  );
  return { router, data, view };
}

function renderDetail(record: unknown, answers: Record<string, Answer>) {
  const router = createRouterStub({
    screen: "resource.detail",
    view: "resource.detail",
    params: { namespace: "shop", resource: "variants", recordId: "v1" },
    query: {},
  });
  const data = createDataStub(answers);
  render(
    <ResourceProviders data={data} router={router.router} description={described} session={ada()}>
      <main>
        <Detail props={{ resource: "shop.variants", data: { record } }} />
      </main>
    </ResourceProviders>,
  );
  return { router, data };
}

function notifications(): string {
  return screen.getByRole("region", { name: "Notifications" }).textContent;
}

test("AC-AVIEW-01 the table's header cells and the visually hidden Actions text", () => {
  const first = renderIndex(shop(), THREE);
  const headers = within(screen.getByRole("table")).getAllByRole("columnheader");
  expect(headers.map((cell) => cell.textContent)).toEqual([
    "SKU",
    "Label",
    "Price",
    "Status",
    "Updated",
    "Actions",
  ]);
  const actions = headers.at(-1);
  if (actions === undefined) throw new Error("no last header cell");
  // The cell stays a cell of the table's layout; only its text is hidden.
  const style = getComputedStyle(actions);
  expect(style.display).toBe("table-cell");
  expect(style.position).toBe("static");
  const box = within(actions).getByText("Actions").getBoundingClientRect();
  expect(box.width).toBeLessThanOrEqual(1);
  expect(box.height).toBeLessThanOrEqual(1);
  expect(screen.getByRole("columnheader", { name: "Actions" })).toBe(actions);
  first.view.unmount();

  const bare = shop();
  const withoutControls = { ...bare, index: { ...bare.index, row_controls: [] } };
  renderIndex(withoutControls, THREE, {
    value: description([withoutControls], { labels: described.labels }),
  });
  expect(within(screen.getByRole("table")).getAllByRole("columnheader")).toHaveLength(5);
});

test("AC-AVIEW-02 typing in the search navigates once, 250 ms after the last key", () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const { router } = renderIndex(shop(), THREE);
  fireEvent.change(screen.getByRole("searchbox", { name: "Search variants" }), {
    target: { value: "red" },
  });
  act(() => {
    vi.advanceTimersByTime(PICKER_SEARCH_DEBOUNCE_MS - 1);
  });
  expect(router.navigations).toHaveLength(0);
  act(() => {
    vi.advanceTimersByTime(1);
  });
  expect(router.navigations).toHaveLength(1);
  const [navigation] = router.navigations;
  expect(navigation?.opts).toEqual({ replace: true });
  const url = new URL(navigation?.to ?? "", "http://admin.test");
  expect(url.pathname).toBe("/admin/shop/variants");
  expect(url.searchParams.get("q")).toBe("red");
  expect(url.searchParams.has("page")).toBe(false);
});

test("AC-AVIEW-03 a sortable header sorts ascending, then descending", async () => {
  const { router } = renderIndex(shop(), THREE);
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "Price" }));
  await user.click(screen.getByRole("button", { name: "Price" }));
  const sorts = router.navigations.map((navigation) =>
    new URL(navigation.to, "http://admin.test").searchParams.get("sort"),
  );
  expect(sorts).toEqual(["price", "-price"]);
  expect(router.navigations.every((navigation) => navigation.opts?.replace === true)).toBe(true);
  expect(screen.getByRole("columnheader", { name: "Price" }).getAttribute("aria-sort")).toBe(
    "descending",
  );
});

test("AC-AVIEW-08 label columns name enumeration values, content types and audit codes", () => {
  const item = resource({
    index: table("kit_item_list", {
      columns: [
        column("label", "via", "Source", { source: "enum:source" }),
        column("label", "type", "Type", { source: "content_type" }),
        column("label", "other", "Other", { source: "content_type" }),
        column("label", "code", "Action", { source: "audit_code" }),
        column("label", "own", "Own", { source: "audit_code" }),
      ],
    }),
  });
  renderIndex(
    item,
    page([
      {
        id: "a",
        via: "mcp",
        type: "article",
        other: "asset",
        code: "published",
        own: "shop.variant_created",
      },
    ]),
    {
      value: description([item], {
        labels: {
          ...described.labels,
          audit_codes: { "shop.variant_created": text("Created variant") },
        },
      }),
    },
  );
  const cells = within(screen.getByRole("table"))
    .getAllByRole("cell")
    .map((cell) => cell.textContent);
  expect(cells).toEqual(["MCP", "Article", "Asset", "Published", "Created variant"]);
});

/** Opens the create dialog "Add variant" of the index. */
async function openCreate(
  user: ReturnType<typeof userEvent.setup>,
  probe?: (name: string, component: string) => void,
  answers: Record<string, Answer> = {},
) {
  const rendered = renderIndex(shop(), page([]), {
    answers: {
      leaf_search: () =>
        Promise.resolve({
          items: [
            {
              leaf: LEAF,
              title: "Hello Oxleaf",
              content_type: "article",
              path: "/news/hello-oxleaf",
              status: "published",
            },
          ],
          total: 1,
          page: 1,
          per_page: 20,
        }),
      ...answers,
    },
    ...(probe === undefined ? {} : { probe }),
  });
  await user.click(screen.getByRole("button", { name: "Add variant" }));
  const dialog = await screen.findByRole("dialog", { name: "Add variant" });
  return { ...rendered, dialog };
}

/** Chooses "Hello Oxleaf" in the dialog's field "Leaf". */
async function chooseLeaf(user: ReturnType<typeof userEvent.setup>, dialog: HTMLElement) {
  await user.click(within(dialog).getByRole("button", { name: "Choose article" }));
  const picker = await screen.findByRole("dialog", { name: "Choose article" });
  await user.click(await within(picker).findByRole("option", { name: /Hello Oxleaf/ }));
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Choose article" })).toBeNull();
  });
}

test("AC-AVIEW-12 the create form renders its fields through the field registry", async () => {
  const renders: [string, string][] = [];
  const user = userEvent.setup();
  const { dialog } = await openCreate(user, (name, component) => {
    renders.push([name, component]);
  });
  const seen = new Map(renders);
  expect(seen.get("fields.leaf")).toBe("RelationField");
  expect(seen.get("fields.sku")).toBe("TextField");
  expect(seen.get("fields.label")).toBe("TextField");
  expect(seen.get("fields.price")).toBe("NumberField");
  expect(seen.get("fields.active")).toBe("BooleanField");
  expect(within(dialog).getByText("Leaf")).toBeTruthy();
  expect(within(dialog).getByRole("textbox", { name: /^SKU/ })).toBeTruthy();
  expect(within(dialog).getByRole("textbox", { name: /^Label/ })).toBeTruthy();
  expect(within(dialog).getByRole("spinbutton", { name: /^Price/ })).toBeTruthy();
  const active = within(dialog).getByRole("switch", { name: /^Active/ });
  expect(active.getAttribute("aria-checked")).toBe("true");
});

test("AC-AVIEW-13 an empty required SKU stops the dispatch and takes focus", async () => {
  const user = userEvent.setup();
  const { dialog, data } = await openCreate(user);
  await chooseLeaf(user, dialog);
  await user.type(within(dialog).getByRole("spinbutton", { name: /^Price/ }), "1999");
  await user.click(within(dialog).getByRole("button", { name: "Create" }));
  const sku = within(dialog).getByRole("textbox", { name: /^SKU/ });
  await waitFor(() => {
    expect(document.activeElement).toBe(sku);
  });
  const field = sku.closest("[data-field]");
  expect(field?.textContent).toContain(english["validation.required"]);
  expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(0);
});

test("AC-AVIEW-14 the server's problems: an extension message below its field, the rest in the summary", async () => {
  setExtensionMessages(described.labels.messages);
  const user = userEvent.setup();
  const { dialog, data } = await openCreate(user, undefined, {
    shop_variant_create: () =>
      Promise.reject(
        new AdminError("validation_failed", 422, "2 problems block saving.", {
          problems: [
            { path: "sku", key: "shop.sku.taken", args: {}, tier: "save" },
            { path: "warehouse", key: "validation.invalid", args: {}, tier: "save" },
          ],
        }),
      ),
  });
  await chooseLeaf(user, dialog);
  await user.type(within(dialog).getByRole("textbox", { name: /^SKU/ }), "HO-RED");
  await user.type(within(dialog).getByRole("textbox", { name: /^Label/ }), "Red");
  await user.type(within(dialog).getByRole("spinbutton", { name: /^Price/ }), "1999");
  await user.click(within(dialog).getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(
      within(dialog).getByRole("textbox", { name: /^SKU/ }).closest("[data-field]")?.textContent,
    ).toContain("This SKU is already used.");
  });
  const dispatched = data.calls.filter((call) => call.kind === "dispatch");
  expect(dispatched).toHaveLength(1);
  expect(dispatched[0]?.name).toBe("shop_variant_create");
  expect(dispatched[0]?.input).toEqual({
    leaf: LEAF,
    sku: "HO-RED",
    label: "Red",
    price: 1999,
    active: true,
  });
  expect(within(dialog).getByText("This value isn't valid.")).toBeTruthy();
});

test("AC-AVIEW-15 the update form sends the key, the base version and the fields once", async () => {
  const pending: ((value: unknown) => void)[] = [];
  const { data, router } = renderDetail(RED, {
    shop_variant_update: () =>
      new Promise((resolve) => {
        pending.push(resolve);
      }),
  });
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "Edit" }));
  const dialog = await screen.findByRole("dialog", { name: "Edit variant" });
  const label = within(dialog).getByRole("textbox", { name: /^Label/ });
  await user.clear(label);
  await user.type(label, "Crimson");
  const save = within(dialog).getByRole("button", { name: "Save" });
  await user.click(save);
  await user.click(save);
  const dispatched = data.calls.filter((call) => call.kind === "dispatch");
  expect(dispatched).toHaveLength(1);
  expect(dispatched[0]?.name).toBe("shop_variant_update");
  expect(dispatched[0]?.input).toEqual({
    variant: "v1",
    base_version: 4,
    label: "Crimson",
    price: 1999,
    active: true,
  });
  for (const answer of pending) answer({ ...RED, label: "Crimson", version: 5 });
  await waitFor(() => {
    expect(notifications()).toContain("Changes saved");
  });
  expect(router.reloads).toHaveLength(1);
});

test("AC-AVIEW-16 Escape on a dirty create dialog asks before it discards", async () => {
  const user = userEvent.setup();
  const { dialog, data } = await openCreate(user);
  const sku = within(dialog).getByRole("textbox", { name: /^SKU/ });
  await user.type(sku, "HO-RED");
  await user.keyboard("{Escape}");
  const ask = await screen.findByRole("alertdialog", { name: "Discard changes?" });
  await user.click(within(ask).getByRole("button", { name: "Keep editing" }));
  await waitFor(() => {
    expect(document.activeElement).toBe(sku);
  });
  expect((sku as HTMLInputElement).value).toBe("HO-RED");
  await user.keyboard("{Escape}");
  const again = await screen.findByRole("alertdialog", { name: "Discard changes?" });
  await user.click(within(again).getByRole("button", { name: "Discard" }));
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: "Add variant" })).toBeNull();
  });
  expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(0);
});

test("discarding a changed form returns focus to the button that opened it", async () => {
  const user = userEvent.setup();
  for (const how of ["keyboard", "pointer"] as const) {
    const { dialog } = await openCreate(user);
    await user.type(within(dialog).getByRole("textbox", { name: /^SKU/ }), "HO-RED");
    await user.keyboard("{Escape}");
    const ask = await screen.findByRole("alertdialog", { name: "Discard changes?" });
    const discard = within(ask).getByRole("button", { name: "Discard" });
    if (how === "keyboard") {
      await waitFor(() => {
        expect(document.activeElement).toBe(
          within(ask).getByRole("button", { name: "Keep editing" }),
        );
      });
      await user.tab();
      expect(document.activeElement).toBe(discard);
      await user.keyboard("{Enter}");
    } else {
      await user.click(discard);
    }
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Add variant" }));
    });
    cleanup();
  }
});

/** A stale save: the server answers `stale_version` with Eddie's change. */
const stale = () =>
  Promise.reject(
    new AdminError("stale_version", 409, "stale", {
      current_version: 5,
      actor: { kind: "user", name: "Eddie Editor" },
      at: "2026-12-01T12:00:00Z",
    }),
  );

test("AC-AVIEW-22 a stale save opens the conflict dialog; Reload takes the server's record", async () => {
  const theirs = { ...RED, label: "Scarlet", version: 5, leaf_title: "Hello Oxleaf" };
  for (const choice of ["Reload", "Cancel"] as const) {
    const { data } = renderDetail(
      { ...RED, leaf_title: "Hello Oxleaf" },
      {
        shop_variant_update: stale,
        shop_variant_get: () => Promise.resolve(theirs),
      },
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Edit" }));
    const dialog = await screen.findByRole("dialog", { name: "Edit variant" });
    const label = within(dialog).getByRole("textbox", { name: /^Label/ });
    await user.clear(label);
    await user.type(label, "Crimson");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    const conflict = await screen.findByRole("alertdialog", {
      name: "This variant changed while you were editing",
    });
    expect(conflict.textContent).toContain("Eddie Editor saved changes at 13:00.");
    await waitFor(() => {
      expect(document.activeElement).toBe(within(conflict).getByRole("button", { name: "Cancel" }));
    });
    await user.click(within(conflict).getByRole("button", { name: choice }));
    if (choice === "Reload") {
      await waitFor(() => {
        expect(
          within(dialog).getByRole<HTMLInputElement>("textbox", { name: /^Label/ }).value,
        ).toBe("Scarlet");
      });
      const reads = data.calls.filter((call) => call.name === "shop_variant_get");
      expect(reads).toHaveLength(1);
      expect(reads[0]?.input).toEqual({ variant: "v1" });
    } else {
      expect(within(dialog).getByRole<HTMLInputElement>("textbox", { name: /^Label/ }).value).toBe(
        "Crimson",
      );
      expect(data.calls.filter((call) => call.name === "shop_variant_get")).toHaveLength(0);
    }
    cleanup();
  }
});

test("AC-AWID-08 the audit entry of an extension code lists its details", async () => {
  const entry = {
    seq: 11,
    at: "2026-12-01T12:00:00Z",
    actor: { kind: "user", user: "u-ada", name: "Ada Admin" },
    source: "admin",
    code: "shop.variant_updated",
    action: "UpdateVariant",
    target: { kind: "shop.variant", id: "v1", label: "HO-RED", state: "exists" },
    site: null,
    site_group: null,
    details: { changed: ["price", "label"], previous_price: 1999 },
  };
  const AuditEntry = widgets.audit_entry.Panel;
  const data = createDataStub({ audit_get: () => Promise.resolve(entry) });
  render(
    <ResourceProviders
      data={data}
      description={description([], {
        labels: {
          ...described.labels,
          audit_codes: { "shop.variant_updated": text("Updated variant") },
        },
      })}
      session={ada()}
    >
      <AuditEntry seq={11} open onOpenChange={() => {}} />
    </ResourceProviders>,
  );
  const panel = await screen.findByRole("dialog", { name: "Audit entry" });
  await waitFor(() => {
    expect(panel.textContent).toContain("Updated variant");
  });
  const terms = within(panel)
    .getAllByRole("term")
    .map((term) => term.textContent);
  expect(terms).toContain("Changed");
  expect(terms).toContain("Previous price");
  const definitions = within(panel)
    .getAllByRole("definition")
    .map((definition) => definition.textContent);
  expect(definitions).toContain('["price","label"]');
  expect(definitions).toContain("1999");
  expect(within(panel).queryByRole("link", { name: "Compare with previous revision" })).toBeNull();
});

test("AC-AEXT-11 a capability list names core, extension and unknown keys", () => {
  const item = resource({
    detail: {
      read: "kit_item_get",
      key_input: "item",
      header_controls: [],
      badges: [],
      tabs: [],
      sections: [
        {
          kind: "list",
          heading: text("Capabilities"),
          member: "capabilities",
          source: "capability",
        },
      ],
    },
    title: "name",
  });
  render(
    <ResourceProviders
      data={createDataStub()}
      router={
        createRouterStub({
          screen: "resource.detail",
          view: "resource.detail",
          params: { namespace: "kit", resource: "items", recordId: "r1" },
        }).router
      }
      description={description([item], {
        labels: {
          ...described.labels,
          capabilities: { "shop.variants.manage": text("Manage variants") },
        },
      })}
    >
      <main>
        <Detail
          props={{
            resource: item.handle,
            data: {
              record: {
                name: "R1",
                capabilities: ["users.manage", "shop.variants.manage", "gone.thing"],
              },
            },
          }}
        />
      </main>
    </ResourceProviders>,
  );
  const list = screen.getByRole("list", { name: "Capabilities" });
  expect(
    within(list)
      .getAllByRole("listitem")
      .map((entry) => entry.textContent),
  ).toEqual(["Manage users", "Manage variants", "gone.thing"]);
});

test("AC-AEXT-12 the audit log's Action filter lists the core codes, then the extension's", async () => {
  const audit = described.resources.find((entry) => entry.handle === "audit");
  if (audit === undefined) throw new Error("resources.gen.ext.json has no audit");
  const router = createRouterStub({
    screen: "audit",
    view: "resource.index",
    params: {},
    query: {},
  });
  render(
    <ResourceProviders data={createDataStub()} router={router.router} description={described}>
      <main>
        <Index props={{ resource: "audit", data: { rows: page([]), options: {} } }} />
      </main>
    </ResourceProviders>,
  );
  await userEvent.setup().click(screen.getByRole("combobox", { name: "Action" }));
  const listbox = await screen.findByRole("listbox");
  const options = within(listbox)
    .getAllByRole("option")
    .map((option) => option.textContent);
  expect(options).toEqual([
    "All actions",
    "Created",
    "Updated",
    "Published",
    "Unpublished",
    "Scheduled publish",
    "Cancelled schedule",
    "Moved to trash",
    "Restored from trash",
    "Purged",
    "Emptied trash",
    "Moved",
    "Reordered",
    "Enabled on site",
    "Disabled on site",
    "Translated",
    "Restored",
    "Uploaded asset",
    "Updated asset",
    "Moved asset",
    "Created folder",
    "Deleted folder",
    "Created redirect",
    "Updated redirect",
    "Deleted redirect",
    "Created token",
    "Revoked token",
    "Invited user",
    "Updated user",
    "Deactivated user",
    "Reactivated user",
    "Created variant",
    "Updated variant",
    "Deleted variant",
  ]);
});

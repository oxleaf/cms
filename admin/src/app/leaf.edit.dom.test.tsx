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
import { id, uxDocument, type DocumentSnapshot } from "../../tests/ux";
import { AdminError } from "../data/errors";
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
  return { data, stub, reload: holder.reload };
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

test("the section Status shows the status badge with its text", () => {
  renderEditScreen(uxDocument("leaf.services@demo-en"), { "demo-en": ALL, "demo-nl": ALL });

  const details = screen.getByRole("complementary", { name: "Details" });
  const text = within(details).getByText(/^Live since /);
  const section = text.closest<HTMLElement>('[data-section="status"]');
  if (section === null) throw new Error("no section Status");
  expect(within(section).getByRole("heading", { name: "Status" })).toBeDefined();
  expect(within(section).getByText("Changed", { exact: true })).toBeDefined();
});

/** A localization entry of `leaf_get`. */
function entry(site: string, state: "enabled" | "disabled" | "absent", status: string) {
  return {
    site,
    state,
    slug: state === "absent" ? null : "x",
    path: state === "absent" ? null : "/x",
    url: null,
    disabled_via: null,
    status,
  };
}

/**
 * A document of a leaf as `leaf_get` answers on `site`: the snapshot of `base`, renamed to `leaf`,
 * with the status, the version and the localization entries given.
 */
function docOf(
  base: DocumentSnapshot,
  leaf: string,
  site: string,
  status: string,
  version: number | null,
  localizations: ReturnType<typeof entry>[],
): DocumentSnapshot {
  const doc = structuredClone(base);
  doc.leaf = leaf;
  doc.site = site;
  doc.status = status;
  doc.version = version as number;
  doc["localizations"] = localizations;
  doc["problems"] = [];
  if (version === null) {
    doc.fields = null as unknown as DocumentSnapshot["fields"];
    doc["draft"] = null;
  }
  return doc;
}

/** "More publish options" › "Publish on sites…", and the dialog it opens. */
async function openPublishOnSites(title: string): Promise<HTMLElement> {
  await userEvent.click(screen.getByRole("button", { name: "More publish options" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "Publish on sites…" }));
  return screen.findByRole("dialog", { name: `Publish ${title} on sites` });
}

/** The row of a site in the dialog's list "Sites". */
function row(dialog: HTMLElement, label: string): HTMLElement {
  const list = within(dialog).getByRole("list", { name: "Sites" });
  const found = within(list)
    .getAllByRole("listitem")
    .find((item) => item.textContent.includes(label));
  if (found === undefined) throw new Error(`no row ${label}`);
  return found;
}

/** The leaf of AC-ADATA-50: Contact, Draft at version 4 on `demo-en`, Changed at 7 on `demo-nl`. */
function contact(site: "demo-en" | "demo-nl"): DocumentSnapshot {
  const base = uxDocument("leaf.services@demo-en");
  const both = [entry("demo-en", "enabled", "draft"), entry("demo-nl", "enabled", "changed")];
  return site === "demo-en"
    ? docOf(base, id("leaf.contact"), "demo-en", "draft", 4, both)
    : docOf(base, id("leaf.contact"), "demo-nl", "changed", 7, both);
}

/** `leaf_get` answering the document of the site the input names. */
function bySite(answer: (site: string) => Promise<unknown>): (input: unknown) => Promise<unknown> {
  return (input) => answer((input as { site: string }).site);
}

/** The dispatched actions, without the reads. */
function dispatched(data: ReturnType<typeof createDataStub>) {
  return data.calls
    .filter((call) => call.kind === "dispatch")
    .map((call) => ({ name: call.name, input: call.input }));
}

test("refreshing the open editor keeps a site unchecked and reads each site only once", async () => {
  const { data, reload } = renderEditScreen(
    contact("demo-en"),
    { "demo-en": ALL, "demo-nl": ALL },
    () => ({
      leaf_get: bySite((site) => Promise.resolve(contact(site as "demo-en" | "demo-nl"))),
      leaf_publish: () => Promise.resolve({ leaf: id("leaf.contact"), version: 5 }),
    }),
  );
  const dialog = await openPublishOnSites("Services");
  const dutch = await within(dialog).findByRole("checkbox", { name: "Publish on Nederlands" });
  await userEvent.click(dutch);
  expect(dutch).toHaveProperty("ariaChecked", "false");
  reload(contact("demo-en"));
  await userEvent.click(within(dialog).getByRole("button", { name: "Publish on 1 site" }));
  expect(data.calls.filter((call) => call.name === "leaf_get")).toHaveLength(2);
  expect(dispatched(data)).toEqual([
    {
      name: "leaf_publish",
      input: { leaf: id("leaf.contact"), site: "demo-en", base_version: 4 },
    },
  ]);
});

test("AC-ADATA-50 Publish on sites publishes each checked site with its own version, then reloads once", async () => {
  const { data, stub } = renderEditScreen(
    contact("demo-en"),
    { "demo-en": ALL, "demo-nl": ALL },
    () => ({
      leaf_get: bySite((site) => Promise.resolve(contact(site as "demo-en" | "demo-nl"))),
      leaf_publish: () => Promise.resolve({ leaf: id("leaf.contact"), version: 1 }),
    }),
  );
  let dispatchedAtReload = -1;
  data.afterDispatch = async () => {
    dispatchedAtReload = dispatched(data).length;
    await stub.router.reload(["leaf", "access", "revision_count"]);
  };

  const dialog = await openPublishOnSites("Services");
  await waitFor(() => {
    expect(within(row(dialog, "English · en")).getByText("Ready")).toBeDefined();
    expect(within(row(dialog, "Nederlands · nl")).getByText("Ready")).toBeDefined();
  });
  expect(within(dialog).getByRole("checkbox", { name: "Publish on English" })).toHaveProperty(
    "ariaChecked",
    "true",
  );
  expect(within(dialog).getByRole("checkbox", { name: "Publish on Nederlands" })).toHaveProperty(
    "ariaChecked",
    "true",
  );
  await userEvent.click(within(dialog).getByRole("button", { name: "Publish on 2 sites" }));

  await waitFor(() => {
    expect(stub.reloads).toHaveLength(1);
  });
  expect(dispatched(data)).toEqual([
    {
      name: "leaf_publish",
      input: { leaf: id("leaf.contact"), site: "demo-en", base_version: 4 },
    },
    {
      name: "leaf_publish",
      input: { leaf: id("leaf.contact"), site: "demo-nl", base_version: 7 },
    },
  ]);
  expect(dispatchedAtReload).toBe(2);
});

test("AC-ADATA-51 a site that fails does not stop the others, and a failed read can be tried again", async () => {
  {
    const { data } = renderEditScreen(
      contact("demo-en"),
      { "demo-en": ALL, "demo-nl": ALL },
      () => ({
        leaf_get: bySite((site) => Promise.resolve(contact(site as "demo-en" | "demo-nl"))),
        leaf_publish: (input) =>
          (input as { site: string }).site === "demo-en"
            ? Promise.reject(new AdminError("stale_version", 409, "stale", { current_version: 5 }))
            : Promise.resolve({ leaf: id("leaf.contact"), version: 7 }),
      }),
    );
    const dialog = await openPublishOnSites("Services");
    const submit = await within(dialog).findByRole("button", { name: "Publish on 2 sites" });
    await waitFor(() => {
      expect(submit).toHaveProperty("disabled", false);
    });
    await userEvent.click(submit);

    await waitFor(() => {
      expect(notifications()).toContain("Published on 1 of 2 sites. 1 has problems.");
    });
    expect(dispatched(data).map((call) => (call.input as { site: string }).site)).toEqual([
      "demo-en",
      "demo-nl",
    ]);
    expect(screen.queryByRole("dialog", { name: /changed while you were editing/ })).toBeNull();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    cleanup();
  }
  {
    let nlReads = 0;
    const { data } = renderEditScreen(
      contact("demo-en"),
      { "demo-en": ALL, "demo-nl": ALL },
      () => ({
        leaf_get: bySite((site) => {
          if (site === "demo-en") return Promise.resolve(contact("demo-en"));
          nlReads += 1;
          return Promise.reject(new AdminError("network", 0, "Failed to fetch"));
        }),
      }),
    );
    const dialog = await openPublishOnSites("Services");
    const alert = await within(row(dialog, "Nederlands · nl")).findByRole("alert");
    const submit = within(dialog).getByRole("button", { name: /^Publish on/ });
    expect(submit).toHaveProperty("disabled", true);
    expect(nlReads).toBe(1);

    await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));

    await waitFor(() => {
      expect(nlReads).toBe(2);
    });
    expect(
      data.calls.filter(
        (call) => call.name === "leaf_get" && (call.input as { site: string }).site === "demo-en",
      ),
    ).toHaveLength(1);
  }
});

test("AC-ADATA-52 a save that a follower could not take says so in a toast that stays", async () => {
  const menu = uxDocument("leaf.mainMenu@demo-en");
  const skipped = [
    {
      site: "demo-nl",
      problems: [{ path: "items", key: "blocks.max", args: { max: 8 }, tier: "save" }],
    },
  ];
  for (const withSkipped of [true, false]) {
    renderEditScreen(menu, { "demo-en": ALL, "demo-nl": ALL }, () => ({
      leaf_update: () =>
        Promise.resolve({
          leaf: menu.leaf,
          site: "demo-en",
          version: menu.version + 1,
          revision: 4,
          status: "changed",
          slug: menu.slug ?? "",
          path: "/_data/main-menu",
          synced_sites: [],
          ...(withSkipped ? { sync_skipped: skipped } : {}),
        }),
    }));
    const title = screen.getByRole("textbox", { name: "Title" });
    await userEvent.type(title, "!");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    const region = screen.getByRole("region", { name: "Notifications" });
    await waitFor(() => {
      expect(screen.getByText(/^Saved at /)).toBeDefined();
    });
    await waitFor(() => {
      expect(region.textContent).toContain(
        withSkipped
          ? "Changes saved. Nederlands could not follow: Items: Maximum of 8 reached."
          : "Changes saved",
      );
    });
    const toasts = [
      ...within(region).queryAllByRole("alert"),
      ...within(region).queryAllByRole("status"),
    ];
    expect(toasts).toHaveLength(1);
    expect(toasts[0]?.getAttribute("role")).toBe(withSkipped ? "alert" : "status");
    if (!withSkipped) expect(region.textContent).not.toContain("could not follow");
    cleanup();
  }
});

/** Team (`demo-en`, Published) for AC-ADATA-53; on `demo-nl` absent, or kept but disabled. */
function team(site: "demo-en" | "demo-nl", nl: "absent" | "disabled"): DocumentSnapshot {
  const base = uxDocument("leaf.services@demo-en");
  const entries = [entry("demo-en", "enabled", "published"), entry("demo-nl", nl, "disabled")];
  return site === "demo-en"
    ? docOf(base, id("leaf.team"), "demo-en", "published", 3, entries)
    : docOf(base, id("leaf.team"), "demo-nl", "disabled", nl === "absent" ? null : 2, entries);
}

test("AC-ADATA-53 a site without the page is enabled as a copy and then published", async () => {
  {
    const { data } = renderEditScreen(
      team("demo-en", "absent"),
      { "demo-en": ALL, "demo-nl": ALL },
      () => ({
        leaf_get: bySite((site) => Promise.resolve(team(site as "demo-en", "absent"))),
        leaf_enable: () => Promise.resolve({ leaf: id("leaf.team"), site: "demo-nl", version: 1 }),
        leaf_publish: () => Promise.resolve({ leaf: id("leaf.team"), version: 1 }),
      }),
    );
    const dialog = await openPublishOnSites("Services");
    const nl = await waitFor(() => {
      const found = row(dialog, "Nederlands · nl");
      expect(within(found).getByText("Not on Nederlands yet")).toBeDefined();
      return found;
    });
    const box = within(nl).getByRole("checkbox", { name: "Enable as a copy and publish" });
    expect(box).toHaveProperty("ariaChecked", "false");

    await userEvent.click(box);
    await userEvent.click(within(dialog).getByRole("button", { name: "Publish on 1 site" }));

    await waitFor(() => {
      expect(dispatched(data)).toHaveLength(2);
    });
    expect(dispatched(data)).toEqual([
      {
        name: "leaf_enable",
        input: { leaf: id("leaf.team"), site: "demo-nl", start_from: "copy" },
      },
      {
        name: "leaf_publish",
        input: { leaf: id("leaf.team"), site: "demo-nl", base_version: 1 },
      },
    ]);
    cleanup();
  }
  {
    renderEditScreen(team("demo-en", "disabled"), { "demo-en": ALL, "demo-nl": ALL }, () => ({
      leaf_get: bySite((site) => Promise.resolve(team(site as "demo-en", "disabled"))),
    }));
    const dialog = await openPublishOnSites("Services");
    const nl = await waitFor(() => {
      const found = row(dialog, "Nederlands · nl");
      expect(within(found).getByText("Not enabled on Nederlands")).toBeDefined();
      return found;
    });
    expect(within(nl).getByRole("checkbox")).toHaveProperty("ariaDisabled", "true");
  }
});

test("AC-ADATA-54 when the page cannot be enabled there, nothing is published and the screen reloads once", async () => {
  const { data, stub } = renderEditScreen(
    team("demo-en", "absent"),
    { "demo-en": ALL, "demo-nl": ALL },
    () => ({
      leaf_get: bySite((site) => Promise.resolve(team(site as "demo-en", "absent"))),
      leaf_enable: () =>
        Promise.reject(new AdminError("conflict", 409, "parent", { reason: "parent_not_enabled" })),
    }),
  );
  data.afterDispatch = async () => {
    await stub.router.reload(["leaf", "access", "revision_count"]);
  };
  const dialog = await openPublishOnSites("Services");
  const nl = await waitFor(() => {
    const found = row(dialog, "Nederlands · nl");
    expect(within(found).getByText("Not on Nederlands yet")).toBeDefined();
    return found;
  });
  await userEvent.click(within(nl).getByRole("checkbox", { name: "Enable as a copy and publish" }));
  await userEvent.click(within(dialog).getByRole("button", { name: "Publish on 1 site" }));

  await waitFor(() => {
    expect(notifications()).toContain("Published on 0 of 1 sites. 1 has problems.");
  });
  expect(dispatched(data).map((call) => call.name)).toEqual(["leaf_enable"]);
  expect(stub.reloads).toHaveLength(1);
});

test("AC-AFORM-53 a child slug that shadows a parent route warns without blocking edits", async () => {
  const doc = { ...uxDocument("leaf.about@demo-en"), route_clash: "quote" };
  renderEditScreen(doc, { "demo-en": ALL });
  const slug = screen.getByRole("textbox", { name: "Slug" });
  expect(slug.getAttribute("aria-invalid")).toBeNull();
  const warning = screen.getByText(/takes precedence over the parent’s “quote” route/);
  expect(slug.getAttribute("aria-describedby")).toBe(warning.id);
  await userEvent.type(slug, "-us");
  expect(warning.isConnected).toBe(false);
});

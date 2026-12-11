import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { SessionContext, createSessionStore } from "../data/session";
import { LeafFormView } from "../form/LeafFormView";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import View from "../routes/leaf.edit";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { createToastStub, id, leafForm, uxDocument, type DocumentName } from "../../tests/ux";
import { setPollInterval } from "./config";
import { conflictHandlers, createLeafConflict } from "./conflict";
import { LeafConflictDialogs } from "./ConflictDialogs";
import { createLeafPresence } from "./presence";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  setPollInterval(15_000);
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
const EDDIE = { kind: "user", user: "u-eddie", name: "Eddie Editor" };
const PAULA = { kind: "user", user: "u-paula", name: "Paula Publisher" };
const AGENT = {
  kind: "token",
  token: "t-agent",
  user: "u-paula",
  name: "Paula Publisher",
  token_name: "Content agent",
};
const AT = "2026-12-01T12:00:00Z";
/** How long a test waits to see that no further poll goes out. */
const QUIET_MS = 300;
const ALL = ["view", "edit", "publish", "delete", "move"];

function presenceAnswer(version: number, trashed: { by: unknown; at: string } | null = null) {
  return {
    version: trashed === null ? version : null,
    status: trashed === null ? "changed" : null,
    updated_at: AT,
    updated_by: EDDIE,
    present: [],
    trashed,
  };
}

/**
 * The edit screen of a document snapshot as `ada`, with the data stub's answers; `panel: null`
 * shows it as a leaf outside every panel.
 */
function renderEditScreen(
  name: DocumentName,
  answers: Record<string, Answer>,
  options: { panel?: string | null } = {},
) {
  const doc = uxDocument(name);
  const data = createDataStub(answers);
  const panel =
    options.panel === undefined
      ? doc.content_type === "article"
        ? "news"
        : "pages"
      : options.panel;
  const props = {
    leaf: doc,
    access: { "demo-en": ALL, "demo-nl": ALL },
    breadcrumb: { panel, ancestors: [] },
    refs: {},
    revision_count: 3,
  };
  const stub = createRouterStub({
    screen: "leaf.edit",
    view: "leaf.edit",
    params: { site: doc.site, leafId: doc.leaf },
    props,
  });
  const navigate = vi.fn((_to: string, _opts?: { replace?: boolean }) => Promise.resolve());
  const setGuard = vi.fn();
  stub.router.navigate = navigate;
  stub.router.setGuard = setGuard;
  render(
    <FormProviders data={data} router={stub.router}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <View props={props} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  return { doc, data, navigate, setGuard };
}

test("AC-ASTATE-09 a clean form takes a newer version, says by whom, and keeps focus", async () => {
  const version = uxDocument("leaf.services@demo-en").version;
  const theirs = uxDocument("leaf.services@demo-en");
  const data = createDataStub({
    presence_poll: () => Promise.resolve(presenceAnswer(version + 1)),
    leaf_get: () =>
      Promise.resolve({
        ...theirs,
        fields: { ...theirs.fields, title: "Services 2" },
        version: version + 1,
      }),
  });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data, toasts });
  const form = leafForm("leaf.services@demo-en", { data, toasts, ...conflictHandlers(conflict) });
  conflict.attach(form);
  render(
    <FormProviders data={data}>
      <LeafFormView
        form={form}
        title="Services"
        readOnly={false}
        editShared
        groupName="Oxleaf Demo"
        leaf={id("leaf.services")}
      />
    </FormProviders>,
  );
  const title = screen.getByRole("textbox", { name: "Title" });
  title.focus();
  expect(document.activeElement).toBe(title);
  const presence = createLeafPresence({ form, conflict, data, intervalMs: 1000 });

  presence.start();
  await waitFor(() => {
    expect(form.values.fields["title"]).toBe("Services 2");
  });
  presence.stop();

  expect(form.baseVersion).toBe(version + 1);
  expect(form.dirty).toBe(false);
  expect(toasts.requested).toContainEqual({
    kind: "success",
    text: "Updated with changes by Eddie Editor.",
  });
  await waitFor(() => {
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Title" }).value).toBe(
      "Services 2",
    );
  });
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Title" }));
  form.destroy();
});

test("AC-ASTATE-16 Escape keeps everything, and the next stale save opens the dialog again", async () => {
  const version = uxDocument("leaf.services@demo-en").version;
  const theirs = uxDocument("leaf.services@demo-en");
  const data = createDataStub({
    leaf_get: () =>
      Promise.resolve({
        ...theirs,
        fields: { ...theirs.fields, title: "Services 2" },
        version: version + 1,
      }),
    leaf_update: () =>
      Promise.reject(
        new AdminError("stale_version", 409, "stale", {
          current_version: version + 1,
          actor: EDDIE,
          at: AT,
        }),
      ),
  });
  const conflict = createLeafConflict({ data });
  const form = leafForm("leaf.services@demo-en", { data, ...conflictHandlers(conflict) });
  conflict.attach(form);
  render(
    <FormProviders data={data}>
      <LeafConflictDialogs
        conflict={conflict}
        form={form}
        schema={form.schema}
        language="en"
        goTo="Pages"
        onGoTo={() => {}}
      />
    </FormProviders>,
  );
  const blocks = form.values.fields["blocks"] as Record<string, unknown>[];
  const text = blocks.findIndex((block) => block["_type"] === "text");
  form.setValue(`fields.blocks[${String(text)}].body`, {
    type: "doc",
    content: [{ type: "paragraph", content: [{ type: "text", text: "Paula's text." }] }],
  });
  await conflict.openDialog({ actor: EDDIE, at: AT });
  const dialog = await screen.findByRole("alertdialog", { name: t("conflict.title") });
  const values = form.values;
  const base = form.base;

  await userEvent.keyboard("{Escape}");

  await waitFor(() => {
    expect(dialog.isConnected).toBe(false);
  });
  expect(form.values).toBe(values);
  expect(form.base).toBe(base);
  expect(form.baseVersion).toBe(version);

  await form.saveNow();

  expect(await screen.findByRole("alertdialog", { name: t("conflict.title") })).toBeDefined();
  expect(data.calls.filter((call) => call.name === "leaf_get")).toHaveLength(2);
  form.destroy();
});

test("AC-ASTATE-17 a stale save of a dirty form opens the dialog naming the agent and what it changed", async () => {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  renderEditScreen("leaf.helloOxleaf@demo-en", {
    presence_poll: () => Promise.resolve(presenceAnswer(doc.version)),
    leaf_update: () =>
      Promise.reject(
        new AdminError("stale_version", 409, "stale", {
          current_version: doc.version + 1,
          actor: AGENT,
          at: AT,
        }),
      ),
    leaf_get: () =>
      Promise.resolve({
        ...doc,
        fields: { ...doc.fields, summary: "Agent edit" },
        version: doc.version + 1,
      }),
  });
  const title = await screen.findByRole("textbox", { name: "Title" });
  await userEvent.type(title, " today");

  await userEvent.click(screen.getByRole("button", { name: "Save" }));

  const dialog = await screen.findByRole("alertdialog", { name: t("conflict.title") });
  expect(dialog.textContent).toContain("Content agent (Paula Publisher)");
  const theirs = within(dialog).getByRole("list", {
    name: "Changed only by Content agent (Paula Publisher)",
  });
  expect(
    within(theirs)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(["Summary"]);
  const both = within(dialog).getByRole("list", { name: t("conflict.both") });
  expect(within(both).queryAllByRole("listitem")).toHaveLength(0);
  await waitFor(() => {
    expect(
      // The modal dialog hides the screen below it from assistive technology.
      screen
        .getAllByRole("status", { hidden: true })
        .some((element) => element.textContent === "Save failed"),
    ).toBe(true);
  });
});

test("AC-ASTATE-18 a save into the trash opens the trashed dialog, stops polling and downloads the form", async () => {
  setPollInterval(50);
  const doc = uxDocument("leaf.services@demo-en");
  const { data } = renderEditScreen("leaf.services@demo-en", {
    presence_poll: () => Promise.resolve(presenceAnswer(doc.version)),
    leaf_update: () =>
      Promise.reject(
        new AdminError("trashed", 410, "trashed", { trashed_by: PAULA, trashed_at: AT }),
      ),
  });
  const title = await screen.findByRole("textbox", { name: "Title" });
  await userEvent.clear(title);
  await userEvent.type(title, "Services 2");
  const files: Blob[] = [];
  const names: string[] = [];
  vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
    files.push(blob as Blob);
    return "blob:changes";
  });
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (
    this: HTMLAnchorElement,
  ) {
    names.push(this.download);
  });

  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  const dialog = await screen.findByRole("alertdialog", { name: t("conflict.trashed.title") });
  const polls = data.calls.filter((call) => call.name === "presence_poll").length;
  const calls = data.calls.length;
  await userEvent.click(
    within(dialog).getByRole("button", { name: t("conflict.trashed.download") }),
  );
  await new Promise((resolve) => setTimeout(resolve, QUIET_MS));

  expect(data.calls.filter((call) => call.name === "presence_poll")).toHaveLength(polls);
  expect(data.calls).toHaveLength(calls);
  expect(names).toHaveLength(1);
  expect(names[0]?.endsWith("-demo-en-changes.json")).toBe(true);
  const json = JSON.parse(await (files[0] as Blob).text()) as {
    fields: { title: string };
    site: string;
    base_version: number;
  };
  expect(json.fields.title).toBe("Services 2");
  expect(json.site).toBe("demo-en");
  expect(json.base_version).toBe(doc.version);
});

test("AC-ASTATE-19 a poll that finds the leaf in the trash opens the trashed dialog, and Go to Pages leaves without the guard", async () => {
  const { data, navigate } = renderEditScreen("leaf.services@demo-en", {
    presence_poll: () => Promise.resolve(presenceAnswer(0, { by: PAULA, at: AT })),
  });

  const dialog = await screen.findByRole("alertdialog", { name: t("conflict.trashed.title") });
  expect(dialog.textContent).toContain("Paula Publisher");
  expect(data.calls.filter((call) => call.kind === "dispatch")).toEqual([]);
  await userEvent.click(within(dialog).getByRole("button", { name: "Go to Pages" }));

  expect(navigate).toHaveBeenCalledWith("/admin/sites/demo-en/panels/pages");
  expect(screen.queryByRole("alertdialog", { name: t("guard.title") })).toBeNull();
});

test("the trashed dialog of a leaf outside every panel offers the way to its site", async () => {
  const { navigate } = renderEditScreen(
    "leaf.services@demo-en",
    { presence_poll: () => Promise.resolve(presenceAnswer(0, { by: PAULA, at: AT })) },
    { panel: null },
  );

  const dialog = await screen.findByRole("alertdialog", { name: t("conflict.trashed.title") });
  expect(
    within(dialog)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Download my changes", "Go to English"]);
  await userEvent.click(within(dialog).getByRole("button", { name: "Go to English" }));

  expect(navigate).toHaveBeenCalledWith("/admin/sites/demo-en");
});

test("a newer version whose read finds the leaf gone opens the trashed dialog without naming the last saver", async () => {
  const doc = uxDocument("leaf.services@demo-en");
  const { data } = renderEditScreen("leaf.services@demo-en", {
    presence_poll: () => Promise.resolve(presenceAnswer(doc.version + 1)),
    leaf_get: () =>
      Promise.reject(
        new AdminError("not_found", 404, "There is no leaf.", {
          resource: "leaf",
          id: doc.leaf,
        }),
      ),
  });

  const dialog = await screen.findByRole("alertdialog", { name: t("conflict.trashed.title") });

  expect(data.calls.some((call) => call.name === "leaf_get")).toBe(true);
  expect(dialog.textContent).not.toContain("Eddie Editor");
  expect(dialog.textContent).toContain("Your changes can't be saved.");
  expect(dialog.textContent).not.toContain("moved it to the trash at");
});

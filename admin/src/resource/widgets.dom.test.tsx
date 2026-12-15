import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test } from "vitest";
import { useState } from "react";
import { AdminError } from "../data/errors";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import {
  field,
  form,
  resource,
  ResourceProviders,
  sessionOf,
  table,
} from "../../tests/stubs/resource";
import { createRouterStub } from "../../tests/stubs/router";
import { id, uxSchema } from "../../tests/ux";
import { ResourceForm } from "./nodes/ResourceForm";
import type { FormFieldJson } from "./types";
import { widgets } from "./widgets";
import { emptyRow, rolesOf } from "./widgets/RoleAssignments";
import { scopeSummary } from "./widgets/ScopeMatrix";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
});

const ROLE_LIST = {
  items: [
    { handle: "administrator", label: "Administrator", description: null, user_count: 1 },
    { handle: "publisher", label: "Publisher", description: null, user_count: 2 },
    { handle: "editor", label: "Editor", description: null, user_count: 4 },
    { handle: "translator", label: "Translator", description: null, user_count: 1 },
    { handle: "viewer", label: "Viewer", description: null, user_count: 1 },
  ],
};

function isDisabled(element: HTMLElement): boolean {
  return (
    element.getAttribute("aria-disabled") === "true" ||
    element.hasAttribute("disabled") ||
    element.hasAttribute("data-disabled")
  );
}

function isChecked(element: HTMLElement): boolean {
  return (
    element.getAttribute("aria-checked") === "true" ||
    (element instanceof HTMLInputElement && element.checked)
  );
}

/** A resource form with one widget field, its dispatches recorded. */
function renderWidgetForm(
  widget: string,
  options: {
    user: Parameters<typeof sessionOf>[0];
    value?: unknown;
    answers?: Record<string, Answer>;
    /** `false`: the server checks that a value is given, as `UpdateUser` does. */
    required?: boolean;
  },
) {
  const data = createDataStub(options.answers ?? {});
  const widgetField: FormFieldJson = field(
    "widget",
    widget === "scope_matrix" ? "scopes" : "assignments",
    widget === "scope_matrix" ? "Scopes" : "Role assignments",
    {
      widget,
      required: options.required ?? true,
      ...(options.value === undefined ? {} : { default: options.value }),
    },
  );
  const description = form("kit_thing_create", [widgetField]);
  const item = resource({ index: table("kit_item_list") });
  render(
    <ResourceProviders
      data={data}
      router={createRouterStub().router}
      session={sessionOf(options.user)}
    >
      <ResourceForm
        form={description}
        resource={item}
        scope={{ data: { options: { roles: ROLE_LIST } } }}
        input={{}}
        idPrefix="t-"
        onDone={() => undefined}
        onError={() => undefined}
      />
    </ResourceProviders>,
  );
  return data;
}

test("AC-AWID-01 the scope matrix offers only what the user holds", () => {
  render(
    <ResourceProviders session={sessionOf("eddie")}>
      <widgets.scope_matrix.Editor
        label="Scopes"
        value={{}}
        onChange={() => undefined}
        error={null}
      />
    </ResourceProviders>,
  );
  const rows = Array.from(document.querySelectorAll("tbody tr")).map(
    (row) => row.querySelector("td")?.textContent,
  );
  expect(rows).toEqual(["Oxleaf Demo – English", "Oxleaf Demo – Nederlands"]);
  const publish = screen.getByRole("checkbox", { name: "Publish on English" });
  const remove = screen.getByRole("checkbox", { name: "Delete on English" });
  expect(isDisabled(publish)).toBe(true);
  expect(isDisabled(remove)).toBe(true);
  expect(document.getElementById(publish.getAttribute("aria-describedby") ?? "")?.textContent).toBe(
    "Your roles don't include Publish on English.",
  );
  expect(isDisabled(screen.getByRole("checkbox", { name: "View on English" }))).toBe(false);
  expect(isDisabled(screen.getByRole("checkbox", { name: "Edit on English" }))).toBe(false);
});

test("AC-AWID-02 Edit checks View, and a form needs one scope", async () => {
  const data = renderWidgetForm("scope_matrix", { user: "eddie" });
  const user = userEvent.setup();
  await user.click(screen.getByRole("checkbox", { name: "Edit on Nederlands" }));
  expect(isChecked(screen.getByRole("checkbox", { name: "View on Nederlands" }))).toBe(true);
  await user.click(screen.getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);
  });
  expect(data.calls[0]?.input).toEqual({ scopes: { "demo-nl": ["view", "edit"] } });
  cleanup();

  const empty = renderWidgetForm("scope_matrix", { user: "eddie" });
  await user.click(screen.getByRole("button", { name: "Create" }));
  expect(await screen.findByText("Choose at least one scope.")).toBeTruthy();
  expect(empty.calls.filter((call) => call.kind === "dispatch")).toHaveLength(0);
});

test("AC-AWID-03 the scope summary", () => {
  expect(scopeSummary({ "demo-nl": ["view", "edit"], "demo-en": ["edit", "view"] }, uxSchema)).toBe(
    "English: View, Edit · Nederlands: View, Edit",
  );
  render(
    <ResourceProviders>
      <widgets.scope_matrix.Summary
        value={{ "demo-nl": ["view", "edit"], "demo-en": ["edit", "view"] }}
      />
    </ResourceProviders>,
  );
  expect(screen.getByText("English: View, Edit · Nederlands: View, Edit")).toBeTruthy();
});

test("AC-AWID-04 the role assignments offer only nora's role, scopes and panels", () => {
  const session = sessionOf("nora");
  const roles = rolesOf(ROLE_LIST);
  render(
    <ResourceProviders session={session}>
      <widgets.role_assignments.Editor
        label="Role assignments"
        value={[emptyRow(session, uxSchema, roles)]}
        onChange={() => undefined}
        roles={roles}
        error={null}
      />
    </ResourceProviders>,
  );
  const role = screen.getByRole("combobox", { name: "Role" });
  expect(
    within(role)
      .getAllByRole("option")
      .map((option) => option.textContent),
  ).toEqual(["Editor"]);
  const scope = screen.getByRole("combobox", { name: "Scope" });
  expect(
    within(scope)
      .getAllByRole("option")
      .map((option) => option.textContent),
  ).toEqual(["All sites in Oxleaf Demo", "Oxleaf Demo – English", "Oxleaf Demo – Nederlands"]);
  const panels = screen.getByRole("group", { name: "Panels" });
  const boxes = within(panels).getAllByRole("checkbox");
  const all = within(panels).getByRole("checkbox", { name: "All panels" });
  expect(isChecked(all)).toBe(false);
  expect(isDisabled(all)).toBe(true);
  const others = boxes.filter((box) => box !== all);
  expect(others).toHaveLength(1);
  expect(others[0]?.closest("label")?.textContent).toBe("News");
  expect(isChecked(others[0] as HTMLElement)).toBe(true);
});

test("an assignment outside the editor's roles, scopes or panels stays visible and unchanged", async () => {
  const foreign = [
    { role: "publisher", scope: { site_group: "demo" }, panels: ["news"] },
    { role: "editor", scope: { site_group: "brand-b" }, panels: "all" },
    { role: "editor", scope: { site_group: "demo" }, panels: ["pages"] },
    { role: "editor", scope: { site_group: "demo" }, panels: "all" },
  ];
  const data = renderWidgetForm("role_assignments", { user: "nora", value: foreign });
  expect(screen.getByText("Publisher · Oxleaf Demo · Panels: News")).toBeTruthy();
  expect(screen.getByText("Editor · Brand B")).toBeTruthy();
  expect(screen.getByText("Editor · Oxleaf Demo · Panels: Pages")).toBeTruthy();
  expect(screen.getByText("Editor · Oxleaf Demo")).toBeTruthy();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Add role assignment" }));
  await userEvent.click(screen.getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(data.calls[0]?.input).toEqual({
      assignments: [
        ...foreign,
        { role: "editor", scope: { site_group: "demo" }, panels: ["news"] },
      ],
    });
  });
});

test("AC-AWID-05 editing role assignments: a panel is required, rows are added and removed", async () => {
  const data = renderWidgetForm("role_assignments", {
    user: "ada",
    value: [{ role: "editor", scope: { site_group: "demo" }, panels: "all" }],
  });
  const user = userEvent.setup();
  await user.click(screen.getByRole("checkbox", { name: "All panels" }));
  await user.click(screen.getByRole("button", { name: "Create" }));
  expect(await screen.findByText("Choose at least one panel.")).toBeTruthy();
  expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(0);

  await user.click(screen.getByRole("checkbox", { name: "News" }));
  await user.click(screen.getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(1);
  });
  expect(data.calls[0]?.input).toEqual({
    assignments: [{ role: "editor", scope: { site_group: "demo" }, panels: ["news"] }],
  });

  await user.click(screen.getByRole("button", { name: "Add role assignment" }));
  const roles = screen.getAllByRole("combobox", { name: "Role" });
  const scopes = screen.getAllByRole("combobox", { name: "Scope" });
  await user.selectOptions(roles[1] as HTMLElement, "viewer");
  await user.selectOptions(scopes[1] as HTMLElement, "site:demo-en");
  await user.click(screen.getAllByRole("button", { name: "Remove" })[0] as HTMLElement);
  await user.click(screen.getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(data.calls.filter((call) => call.kind === "dispatch")).toHaveLength(2);
  });
  expect(data.calls[1]?.input).toEqual({
    assignments: [{ role: "viewer", scope: { site: "demo-en" }, panels: "all" }],
  });
});

function lines(testId: string): (string | null)[] {
  return Array.from(screen.getByTestId(testId).querySelectorAll("span > span")).map(
    (line) => line.textContent,
  );
}

test("AC-AWID-06 the role assignments summary", () => {
  render(
    <ResourceProviders>
      <div data-testid="one">
        <widgets.role_assignments.Summary
          value={[
            { role: "translator", scope: { site: "demo-nl" }, panels: "all" },
            { role: "viewer", scope: { site: "demo-en" }, panels: "all" },
          ]}
        />
      </div>
      <div data-testid="two">
        <widgets.role_assignments.Summary
          value={[{ role: "editor", scope: { site_group: "demo" }, panels: ["news"] }]}
        />
      </div>
    </ResourceProviders>,
  );
  expect(lines("one")).toEqual([
    "Translator · Oxleaf Demo – Nederlands",
    "Viewer · Oxleaf Demo – English",
  ]);
  expect(lines("two")).toEqual(["Editor · Oxleaf Demo · Panels: News"]);
});

/** Entry 8 of the UX fixture's audit log, as `audit_get` returns it. */
const ENTRY_8 = {
  seq: 8,
  at: "2026-11-28T14:00:00Z",
  actor: { kind: "user", user: id("user.eddie"), name: "Eddie Editor" },
  source: "admin",
  code: "updated",
  action: "UpdateLeaf",
  target: { kind: "leaf", id: id("leaf.services"), label: "Services", state: "exists" },
  site: "demo-en",
  site_group: "demo",
  details: {
    changed_fields: ["blocks"],
    slug_changed: false,
    revision: 3,
    previous_revision: 2,
    synced_sites: [],
  },
};

function AuditPanel() {
  const [open, setOpen] = useState(true);
  return <widgets.audit_entry.Panel seq={8} open={open} onOpenChange={setOpen} />;
}

test("AC-AWID-07 the audit entry slide-over", async () => {
  const data = createDataStub({ audit_get: () => Promise.resolve(ENTRY_8) });
  render(
    <ResourceProviders data={data} session={sessionOf("ada")}>
      <AuditPanel />
    </ResourceProviders>,
  );
  const panel = await screen.findByRole("dialog", { name: "Audit entry" });
  expect(await within(panel).findByText("Blocks")).toBeTruthy();
  const link = within(panel).getByRole("link", { name: "Compare with previous revision" });
  expect(link.getAttribute("href")).toBe(
    `/admin/sites/demo-en/leaves/${id("leaf.services")}/revisions/3?compare=2`,
  );
  expect(within(panel).queryByRole("button", { name: "Edit" })).toBeNull();
  expect(within(panel).queryByRole("button", { name: "Delete" })).toBeNull();
  expect(within(panel).queryByRole("link", { name: "Edit" })).toBeNull();
  expect(within(panel).queryByRole("link", { name: "Delete" })).toBeNull();
  expect(data.calls).toEqual([{ kind: "read", name: "audit_get", input: { seq: 8 } }]);
});

test("the role assignment editor of an administrator offers every role", () => {
  const roles = rolesOf(ROLE_LIST);
  render(
    <ResourceProviders session={sessionOf("ada")}>
      <widgets.role_assignments.Editor
        label="Role assignments"
        value={[{ role: "editor", scope: { site_group: "demo" }, panels: "all" }]}
        onChange={() => undefined}
        roles={roles}
        error={null}
      />
    </ResourceProviders>,
  );
  expect(
    within(screen.getByRole("combobox", { name: "Role" }))
      .getAllByRole("option")
      .map((option) => option.textContent),
  ).toEqual(["Administrator", "Publisher", "Editor", "Translator", "Viewer"]);
});

/** A `validation_failed` answer with one problem. */
function refusedWith(path: string, key: string) {
  return Promise.reject(
    new AdminError("validation_failed", 422, "invalid", { problems: [{ path, key, args: {} }] }),
  );
}

test("the server's problems on role assignments show at the picker, take focus and clear on a valid edit", async () => {
  let refusal: [string, string] | null = ["assignments", "users.rolesRequired"];
  const data = renderWidgetForm("role_assignments", {
    user: "ada",
    required: false,
    value: [{ role: "editor", scope: { site_group: "demo" }, panels: "all" }],
    answers: {
      kit_thing_create: () =>
        refusal === null ? Promise.resolve({}) : refusedWith(refusal[0], refusal[1]),
    },
  });
  const dispatched = () => data.calls.filter((call) => call.kind === "dispatch");
  const user = userEvent.setup();
  const picker = screen.getByRole("group", { name: "Role assignments" });
  await user.click(within(picker).getByRole("button", { name: "Remove" }));
  await user.click(screen.getByRole("button", { name: "Create" }));
  expect(await within(picker).findByText("Add at least one role.")).toBeTruthy();
  expect(dispatched()[0]?.input).toEqual({ assignments: [] });
  expect(screen.queryByText("Fix these problems:")).toBeNull();
  await waitFor(() => {
    expect(document.activeElement).toBe(
      within(picker).getByRole("button", { name: "Add role assignment" }),
    );
  });

  await user.click(within(picker).getByRole("button", { name: "Add role assignment" }));
  expect(within(picker).queryByText("Add at least one role.")).toBeNull();

  // A problem below the input, on one assignment's panels, shows at the picker too.
  refusal = ["assignments.0.panels", "users.choosePanel"];
  await user.click(screen.getByRole("button", { name: "Create" }));
  expect(await within(picker).findByText("Choose at least one panel.")).toBeTruthy();
  expect(screen.queryByText("Fix these problems:")).toBeNull();
  await user.selectOptions(within(picker).getByRole("combobox", { name: "Role" }), "viewer");
  expect(within(picker).queryByText("Choose at least one panel.")).toBeNull();

  refusal = null;
  await user.click(screen.getByRole("button", { name: "Create" }));
  await waitFor(() => {
    expect(dispatched()).toHaveLength(3);
  });
  expect(within(picker).queryByRole("alert")).toBeNull();
});

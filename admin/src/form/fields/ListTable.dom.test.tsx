import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { FormProviders } from "../../../tests/stubs/providers";
import { tableSchema, uxDocument } from "../../../tests/ux";
import { LeafFormView } from "../LeafFormView";
import { createLeafForm, type LeafForm } from "../model";
import type { StoredItem } from "../types";

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
});

const MONDAY = "a0000000-0000-4000-8000-000000000001";
const TUESDAY = "a0000000-0000-4000-8000-000000000002";

function row(uid: string, day: string): StoredItem {
  return {
    _uid: uid,
    day,
    places: 4,
    audience: "everyone",
    since: null,
    email: null,
    closed: false,
  };
}

function hoursForm(items: StoredItem[], readOnly = false): LeafForm {
  const doc = uxDocument("leaf.settings@demo-en");
  const form = createLeafForm({
    schema: tableSchema,
    contentType: doc.content_type,
    values: { slug: "", fields: { ...doc.fields, opening_hours: items } },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
  });
  render(
    <FormProviders schema={tableSchema}>
      <LeafFormView
        form={form}
        title="Settings"
        readOnly={readOnly}
        editShared
        groupName="Oxleaf Demo"
        leaf={form.leaf}
      />
    </FormProviders>,
  );
  return form;
}

const hours = (form: LeafForm) => form.getValue("fields.opening_hours") as StoredItem[];
const table = () => screen.getByRole("table", { name: "Opening hours" });

/** Chooses `action` in the menu of row `n`. */
async function choose(n: number, action: string): Promise<void> {
  await userEvent.click(screen.getByRole("button", { name: `Actions for row ${String(n)}` }));
  await userEvent.click(await screen.findByRole("menuitem", { name: action }));
}

test("a list declared as a table shows a column per field and a named control per cell", async () => {
  const form = hoursForm([row(MONDAY, "Mon"), row(TUESDAY, "Tue")]);

  const headers = within(table()).getAllByRole("columnheader");
  expect(headers.map((header) => header.textContent)).toEqual([
    "Row",
    "Day*",
    "Places",
    "Open to",
    expect.stringMatching(/^SinceFirst day Time zone: /),
    "Email",
    "Closed",
    "Actions",
  ]);
  expect(within(table()).getAllByRole("rowheader")).toHaveLength(2);
  const day = screen.getByRole("textbox", { name: "Day, row 2" });
  expect(day.getAttribute("aria-required")).toBe("true");
  // The help text and the time zone stand in the header once, and describe every cell below it.
  expect(screen.getAllByText(/Time zone:/)).toHaveLength(1);
  expect(screen.getByLabelText("Since, row 1")).toBe(
    screen.getAllByLabelText(/^Since/, { selector: "input" })[0],
  );
  const since = document.getElementById(
    screen.getByLabelText("Since, row 1").getAttribute("aria-describedby") ?? "",
  );
  expect(since?.textContent).toMatch(/^First day Time zone: /);

  await userEvent.clear(day);
  await userEvent.type(day, "Wed");
  await userEvent.clear(screen.getByRole("spinbutton", { name: "Places, row 1" }));
  await userEvent.type(screen.getByRole("spinbutton", { name: "Places, row 1" }), "7");
  await userEvent.click(screen.getByRole("switch", { name: "Closed, row 2" }));
  await userEvent.click(screen.getByRole("combobox", { name: "Open to, row 1" }));
  await userEvent.click(await screen.findByRole("option", { name: "Members" }));

  expect(hours(form)).toEqual([
    { ...row(MONDAY, "Mon"), places: 7, audience: "members" },
    { ...row(TUESDAY, "Wed"), closed: true },
  ]);
  form.destroy();
});

test("a problem shows in its own cell", async () => {
  const form = hoursForm([row(MONDAY, "Mon"), row(TUESDAY, "Tue")]);
  const day = screen.getByRole("textbox", { name: "Day, row 2" });
  await userEvent.type(day, "sday");
  await userEvent.tab();

  const cell = day.closest("td") as HTMLElement;
  expect(within(cell).getByText("Use 5 characters or fewer.")).toBeDefined();
  expect(day.getAttribute("aria-invalid")).toBe("true");
  expect(day.getAttribute("aria-describedby")).toBe(`${day.id}-error`);
  expect(
    screen.getByRole("textbox", { name: "Day, row 1" }).getAttribute("aria-invalid"),
  ).toBeNull();
  form.destroy();
});

test("rows are added, duplicated, moved and removed, up to the maximum", async () => {
  const form = hoursForm([]);
  expect(screen.queryByRole("table")).toBeNull();
  const add = screen.getByRole("button", { name: "Add opening hours" });

  await userEvent.click(add);
  const first = screen.getByRole("textbox", { name: "Day, row 1" });
  expect(document.activeElement).toBe(first);
  await userEvent.type(first, "Mon");
  await choose(1, "Duplicate");
  await userEvent.type(screen.getByRole("textbox", { name: "Day, row 2" }), "2");
  expect(hours(form).map((item) => item["day"])).toEqual(["Mon", "Mon2"]);
  expect(new Set(hours(form).map((item) => item["_uid"])).size).toBe(2);

  await userEvent.click(add);
  expect(add.getAttribute("aria-disabled")).toBe("true");
  expect(screen.getByText("Maximum of 3 reached.")).toBeDefined();
  await userEvent.click(add);
  expect(hours(form)).toHaveLength(3);

  await choose(2, "Move up");
  expect(hours(form).map((item) => item["day"])).toEqual(["Mon2", "Mon", ""]);
  await choose(3, "Remove");
  expect(hours(form).map((item) => item["day"])).toEqual(["Mon2", "Mon"]);
  // The menu button went with its row: focus goes to a neighbour, and to "Add" after the last.
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Reorder row 2" }));
  });
  await choose(1, "Remove");
  await waitFor(() => {
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Reorder row 1" }));
  });
  await choose(1, "Remove");
  await waitFor(() => {
    expect(document.activeElement).toBe(add);
  });
  form.destroy();
});

test("a reader gets the table without handles and actions", () => {
  const form = hoursForm([row(MONDAY, "Mon")], true);

  expect(screen.getByRole("textbox", { name: "Day, row 1" })).toHaveProperty("disabled", true);
  expect(within(table()).queryByRole("button")).toBeNull();
  expect(screen.queryByRole("button", { name: "Add opening hours" })).toBeNull();
  // Nothing in it takes focus, so the table itself does: the keyboard can then scroll it.
  const region = screen.getByRole("region", { name: "Opening hours" });
  expect(region.tabIndex).toBe(0);
  expect(region.contains(table())).toBe(true);
  form.destroy();
});

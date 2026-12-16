import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { createSessionStore, type SessionStore } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { id } from "../../tests/ux";
import { DeleteLeafDialog } from "./DeleteLeafDialog";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function renderDialog(answers: Record<string, Answer>, session?: SessionStore) {
  const data = createDataStub(answers);
  const onDeleted = vi.fn();
  render(
    <FormProviders data={data} {...(session === undefined ? {} : { session })}>
      <DeleteLeafDialog
        open
        onClose={() => {}}
        leaf={id("leaf.about")}
        title="About us"
        groupName="Demo"
        onDeleted={onDeleted}
      />
    </FormProviders>,
  );
  return { data, onDeleted };
}

const checks = (data: ReturnType<typeof createDataStub>) =>
  data.calls.filter((call) => call.name === "leaf_delete_check").length;

test("a failed delete check is unknown, never nothing to warn about: Move to trash stays disabled until Try again reads the child count", async () => {
  let reads = 0;
  const { data } = renderDialog({
    leaf_delete_check: () => {
      reads += 1;
      return reads === 1
        ? Promise.reject(new AdminError("network", 0, "offline"))
        : Promise.resolve({ child_count: 1, blocking: [], total: 0 });
    },
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move About us to the trash?" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    true,
  );

  const user = userEvent.setup();
  await user.click(within(alert).getByRole("button", { name: "Try again" }));

  expect(await within(dialog).findByText("1 child item is moved to the trash too.")).toBeTruthy();
  expect(within(dialog).queryByRole("alert")).toBeNull();
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  expect(confirm).toHaveProperty("disabled", true);
  await user.click(
    within(dialog).getByRole("checkbox", {
      name: "I understand that 1 child item is moved to the trash too.",
    }),
  );
  expect(confirm).toHaveProperty("disabled", false);
  expect(checks(data)).toBe(2);
});

test("a delete refused as in use whose check then fails shows the load error instead of the old confirmation", async () => {
  let reads = 0;
  const { data, onDeleted } = renderDialog({
    leaf_delete_check: () => {
      reads += 1;
      return reads === 1
        ? Promise.resolve({ child_count: 0, blocking: [], total: 0 })
        : Promise.reject(new AdminError("internal", 500, "boom"));
    },
    leaf_delete: () => Promise.reject(new AdminError("in_use", 409, "In use.")),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move About us to the trash?" });
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  await vi.waitFor(() => {
    expect(confirm).toHaveProperty("disabled", false);
  });

  await userEvent.setup().click(confirm);

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(checks(data)).toBe(2);
  expect(onDeleted).not.toHaveBeenCalled();
});

test("a delete blocked only by usages the user may not view stays blocked: no Move to trash, the count of places and no empty Used in list", async () => {
  const { data, onDeleted } = renderDialog({
    leaf_delete_check: () => Promise.resolve({ child_count: 0, blocking: [], total: 2 }),
  });

  const dialog = await screen.findByRole("alertdialog", { name: "About us can't be deleted" });

  expect(within(dialog).getByText("It's used in 2 places. Remove it there first.")).toBeTruthy();
  expect(within(dialog).queryByText("Used in")).toBeNull();
  expect(within(dialog).queryByRole("list")).toBeNull();
  expect(within(dialog).queryByRole("button", { name: "Move to trash" })).toBeNull();
  expect(
    within(dialog)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Close"]);
  expect(data.calls.some((call) => call.name === "leaf_delete")).toBe(false);
  expect(onDeleted).not.toHaveBeenCalled();
});

/** A blocking row of `leaf_delete_check` with one path into `leaf.contact`. */
const usage = (
  leaf: string,
  site: string,
  title: string,
  contentType: string,
  path: string,
  schemaPath: string,
) => ({
  leaf,
  site,
  site_group: "demo",
  content_type: contentType,
  title,
  path: null,
  status: "published",
  paths: [
    {
      field_path: path,
      schema_path: schemaPath,
      target: { kind: "leaf", id: id("leaf.contact") },
      in_draft: true,
      in_live: true,
    },
  ],
});

test("the blocked delete labels each usage by its schema path at once, without reading the referencing documents", async () => {
  const { data } = renderDialog({
    leaf_delete_check: () =>
      Promise.resolve({
        child_count: 0,
        blocking: [
          usage(
            id("leaf.mainMenu"),
            "demo-en",
            "Main menu",
            "menu",
            "items.6f1d1c3e-8a52-4c1b-9d0e-3b7a2f4c5d61.link",
            "items.link",
          ),
          usage(
            id("leaf.about"),
            "demo-en",
            "About us",
            "page",
            "blocks.0c9e8f7a-1b2c-4d3e-8f4a-5b6c7d8e9f01.link",
            "blocks.cta.link",
          ),
        ],
        total: 2,
      }),
  });

  const dialog = await screen.findByRole("alertdialog", { name: "About us can't be deleted" });

  expect(
    within(dialog)
      .getAllByRole("link")
      .map((link) => link.textContent),
  ).toEqual([
    "Main menu · English · Items › Link",
    "About us · English · Blocks › Call to action › Link",
  ]);
  expect(data.calls.filter((call) => call.name === "leaf_get")).toHaveLength(0);
});

test("AC-ADATA-56 the blocked leaf delete links to the first 20 places the user may view and counts the rest of them", async () => {
  // 23 usages, of which 21 are in leaves the user may view.
  const blocking = Array.from({ length: 21 }, (_, n) =>
    usage(
      `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`,
      "demo-en",
      `Page ${String(n + 1)}`,
      "page",
      `blocks.0c9e8f7a-1b2c-4d3e-8f4a-${String(n).padStart(12, "0")}.link`,
      "blocks.cta.link",
    ),
  );
  renderDialog({
    leaf_delete_check: () => Promise.resolve({ child_count: 0, blocking, total: 23 }),
  });

  const dialog = await screen.findByRole("alertdialog", { name: "About us can't be deleted" });

  expect(within(dialog).getByText("It's used in 23 places. Remove it there first.")).toBeTruthy();
  expect(
    within(dialog)
      .getAllByRole("link")
      .map((link) => link.textContent),
  ).toEqual(
    Array.from(
      { length: 20 },
      (_, n) => `Page ${String(n + 1)} · English · Blocks › Call to action › Link`,
    ),
  );
  // 23 places, of which the links cover 20.
  expect(within(dialog).getByText("and 3 more")).toBeTruthy();
});

test("AC-ADATA-56 the leaf delete counts the places beyond the rows the server sends", async () => {
  // 120 usages; the server sends the first 50 the user may view.
  const blocking = Array.from({ length: 50 }, (_, n) =>
    usage(
      `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`,
      "demo-en",
      `Page ${String(n + 1)}`,
      "page",
      `blocks.0c9e8f7a-1b2c-4d3e-8f4a-${String(n).padStart(12, "0")}.link`,
      "blocks.cta.link",
    ),
  );
  renderDialog({
    leaf_delete_check: () => Promise.resolve({ child_count: 0, blocking, total: 120 }),
  });

  const dialog = await screen.findByRole("alertdialog", { name: "About us can't be deleted" });

  expect(within(dialog).getAllByRole("link")).toHaveLength(20);
  expect(within(dialog).getByText("and 100 more")).toBeTruthy();
});

test("a delete check refused because the leaf is in the trash shows the refusal without Try again", async () => {
  const { data } = renderDialog({
    leaf_delete_check: () => Promise.reject(new AdminError("trashed", 410, "In the trash.")),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move About us to the trash?" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("This item is in the trash.");
  expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(checks(data)).toBe(1);
});

/** The session context before a refusal, and the one `session_get` answers after it. */
const BEFORE = { user: { name: "Ada Admin" }, access: { capabilities: [], sites: [] } };
const AFTER = { user: { name: "Ada Admin" }, access: { capabilities: ["assets.view"], sites: [] } };

test("a delete check refused for permission says so without Try again and reads the session again into the session store", async () => {
  const session = createSessionStore(BEFORE);
  const { data } = renderDialog(
    {
      leaf_delete_check: () => Promise.reject(new AdminError("permission_denied", 403, "Denied.")),
      session_get: () => Promise.resolve(AFTER),
    },
    session,
  );
  const dialog = await screen.findByRole("alertdialog", { name: "Move About us to the trash?" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("You don't have permission to do this.");
  expect(within(alert).queryByRole("button", { name: "Try again" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    true,
  );
  await vi.waitFor(() => {
    expect(data.calls.filter((call) => call.name === "session_get")).toHaveLength(1);
  });
  // The controls that offered the dialog follow the access the answer holds.
  await vi.waitFor(() => {
    expect(session.get()).toBe(AFTER);
  });
});

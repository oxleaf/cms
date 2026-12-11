import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { BulkTrashDialog, type BulkRow } from "./BulkDialogs";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const HELLO: BulkRow = { leaf: "leaf-hello", title: "Hello Oxleaf", content_type: "article" };
const NOTES: BulkRow = { leaf: "leaf-notes", title: "Release notes", content_type: "article" };
const DRAFT: BulkRow = { leaf: "leaf-draft", title: "Draft article", content_type: "article" };

/** The list's bulk "Delete" dialog over `rows`; closing it unmounts it, as the list does. */
function renderDialog(rows: readonly BulkRow[], answers: Record<string, Answer>) {
  const data = createDataStub(answers);
  const router = createRouterStub();
  const onClose = vi.fn();
  function Host() {
    const [open, setOpen] = useState(true);
    return open ? (
      <BulkTrashDialog
        open
        onClose={() => {
          onClose();
          setOpen(false);
        }}
        rows={rows}
        groupName="Demo"
      />
    ) : null;
  }
  render(
    <FormProviders data={data} router={router.router}>
      <Host />
    </FormProviders>,
  );
  return { data, router, onClose };
}

const free = () => Promise.resolve({ child_count: 0, blocking: [], total: 0 });
const deletes = (data: ReturnType<typeof createDataStub>) =>
  data.calls
    .filter((call) => call.name === "leaf_delete")
    .map((call) => (call.input as { leaf: string }).leaf);

test("the bulk Delete skips a row whose subtree is in use, and its toast counts the rows it moved", async () => {
  const { data, router, onClose } = renderDialog([HELLO, NOTES, DRAFT], {
    leaf_delete_check: (input) =>
      (input as { leaf: string }).leaf === NOTES.leaf
        ? Promise.resolve({ child_count: 0, blocking: [], total: 2 })
        : free(),
    leaf_delete: () => Promise.resolve({}),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 3 items to the trash?" });
  expect(await within(dialog).findByText("Can't delete: used in 2 places")).toBeTruthy();
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  expect(confirm).toHaveProperty("disabled", false);

  const user = userEvent.setup();
  await user.click(confirm);

  const toast = (await screen.findByText("Moved 2 items to the trash.")).closest<HTMLElement>(
    "[role=status]",
  );
  expect(deletes(data)).toEqual([HELLO.leaf, DRAFT.leaf]);
  expect(onClose).toHaveBeenCalledTimes(1);
  if (toast === null) throw new Error("the toast has no status element");
  await user.click(within(toast).getByRole("button", { name: "View trash" }));
  expect(router.navigations.at(-1)?.to).toBe("/admin/trash");
});

test("a failed delete check in the bulk Delete is unknown, never unused: Move to trash stays disabled until Try again reads it", async () => {
  let notes = 0;
  const { data } = renderDialog([HELLO, NOTES], {
    leaf_delete_check: (input) => {
      if ((input as { leaf: string }).leaf !== NOTES.leaf) return free();
      notes += 1;
      return notes === 1
        ? Promise.reject(new AdminError("network", 0, "offline"))
        : Promise.resolve({ child_count: 0, blocking: [], total: 3 });
    },
    leaf_delete: () => Promise.resolve({}),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    true,
  );

  await userEvent.setup().click(within(alert).getByRole("button", { name: "Try again" }));

  expect(await within(dialog).findByText("Can't delete: used in 3 places")).toBeTruthy();
  expect(within(dialog).queryByRole("alert")).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    false,
  );
  expect(data.calls.filter((call) => call.name === "leaf_delete_check")).toHaveLength(3);
  expect(deletes(data)).toEqual([]);
});

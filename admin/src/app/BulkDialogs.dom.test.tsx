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

test("a bulk Delete where one delete fails says so, and the success toast counts only the others", async () => {
  const { data, onClose } = renderDialog([HELLO, NOTES, DRAFT], {
    leaf_delete_check: free,
    leaf_delete: (input) =>
      (input as { leaf: string }).leaf === NOTES.leaf
        ? Promise.reject(new AdminError("internal", 500, "boom"))
        : Promise.resolve({}),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 3 items to the trash?" });
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  await vi.waitFor(() => {
    expect(confirm).toHaveProperty("disabled", false);
  });

  await userEvent.setup().click(confirm);

  expect(await screen.findByText("Moved 2 items to the trash.")).toBeTruthy();
  expect(await screen.findByText("Something went wrong. Try again.")).toBeTruthy();
  expect(deletes(data)).toEqual([HELLO.leaf, NOTES.leaf, DRAFT.leaf]);
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a bulk Delete where every delete fails shows no success toast", async () => {
  const { onClose } = renderDialog([HELLO, NOTES], {
    leaf_delete_check: free,
    leaf_delete: () => Promise.reject(new AdminError("network", 0, "offline")),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  await vi.waitFor(() => {
    expect(confirm).toHaveProperty("disabled", false);
  });

  await userEvent.setup().click(confirm);

  expect(await screen.findByText("Something went wrong. Try again.")).toBeTruthy();
  expect(screen.queryByText(/to the trash\.$/)).toBeNull();
  expect(screen.queryByRole("button", { name: "View trash" })).toBeNull();
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a row whose delete check is refused shows the refusal under it without Try again and is skipped", async () => {
  const { data } = renderDialog([HELLO, NOTES], {
    leaf_delete_check: (input) =>
      (input as { leaf: string }).leaf === NOTES.leaf
        ? Promise.reject(new AdminError("trashed", 410, "In the trash."))
        : free(),
    leaf_delete: () => Promise.resolve({}),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });

  expect(await within(dialog).findByText("This item is in the trash.")).toBeTruthy();
  expect(within(dialog).queryByRole("alert")).toBeNull();
  expect(within(dialog).queryByRole("button", { name: "Try again" })).toBeNull();
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  expect(confirm).toHaveProperty("disabled", false);

  await userEvent.setup().click(confirm);

  expect(await screen.findByText("Moved 1 item to the trash.")).toBeTruthy();
  expect(deletes(data)).toEqual([HELLO.leaf]);
});

import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { AdminError } from "../data/errors";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub, type Answer } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { BulkTrashAssetsDialog, MoveAssetsDialog, type SelectedAsset } from "./AssetDialogs";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const OFFICE: SelectedAsset = { id: "asset-office", filename: "office.png" };
const BANNER: SelectedAsset = { id: "asset-banner", filename: "unused-banner.webp" };

/** The bulk "Delete" dialog of the library over `assets`; `rerender` hands it another selection. */
function renderDialog(assets: readonly SelectedAsset[], answers: Record<string, Answer>) {
  const data = createDataStub(answers);
  const onDone = vi.fn();
  const tree = (selection: readonly SelectedAsset[]) => (
    <FormProviders data={data}>
      <BulkTrashAssetsDialog open assets={selection} onClose={() => {}} onDone={onDone} />
    </FormProviders>
  );
  const { rerender } = render(tree(assets));
  return {
    data,
    onDone,
    rerender: (selection: readonly SelectedAsset[]) => {
      rerender(tree(selection));
    },
  };
}

const usageReads = (data: ReturnType<typeof createDataStub>) =>
  data.calls.filter((call) => call.name === "asset_usages").length;

const unused = () => Promise.resolve({ total: 0, hidden: 0, items: [] });

test("the bulk Delete of the library keeps the selection it opened with: a new render reads no usage again and a cleared selection keeps the list", async () => {
  const { data, rerender } = renderDialog([OFFICE, BANNER], { asset_usages: unused });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  await vi.waitFor(() => {
    expect(confirm).toHaveProperty("disabled", false);
  });

  rerender([{ ...OFFICE }, { ...BANNER }]);
  rerender([]);

  expect(screen.getByRole("alertdialog", { name: "Move 2 items to the trash?" })).toBeTruthy();
  expect(within(dialog).getByText("office.png")).toBeTruthy();
  expect(within(dialog).getByText("unused-banner.webp")).toBeTruthy();
  expect(usageReads(data)).toBe(2);
});

test("a failed usage read of the bulk Delete is unknown, never unused: Move to trash stays disabled until Try again reads it", async () => {
  let banner = 0;
  const { data } = renderDialog([OFFICE, BANNER], {
    asset_usages: (input) => {
      if ((input as { asset: string }).asset !== BANNER.id) return unused();
      banner += 1;
      return banner === 1 ? Promise.reject(new AdminError("network", 0, "offline")) : unused();
    },
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });

  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain("Something went wrong. Try again.");
  expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
    "disabled",
    true,
  );

  await userEvent.setup().click(within(alert).getByRole("button", { name: "Try again" }));

  await vi.waitFor(() => {
    expect(within(dialog).getByRole("button", { name: "Move to trash" })).toHaveProperty(
      "disabled",
      false,
    );
  });
  expect(within(dialog).queryByRole("alert")).toBeNull();
  expect(usageReads(data)).toBe(3);
});

test("a bulk Delete that fails for one asset says so, and the success toast counts only the others", async () => {
  const { data, onDone } = renderDialog([OFFICE, BANNER], {
    asset_usages: unused,
    asset_delete: (input) =>
      (input as { asset: string }).asset === OFFICE.id
        ? Promise.reject(new AdminError("internal", 500, "boom"))
        : Promise.resolve({}),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  await vi.waitFor(() => {
    expect(confirm).toHaveProperty("disabled", false);
  });

  await userEvent.setup().click(confirm);

  expect(await screen.findByText("Moved 1 item to the trash.")).toBeTruthy();
  expect(await screen.findByText("Something went wrong. Try again.")).toBeTruthy();
  expect(data.calls.filter((call) => call.name === "asset_delete")).toHaveLength(2);
  expect(onDone).toHaveBeenCalledTimes(1);
});

test("a bulk Delete where every asset fails shows no success toast", async () => {
  renderDialog([OFFICE], {
    asset_usages: unused,
    asset_delete: () => Promise.reject(new AdminError("internal", 500, "boom")),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 1 item to the trash?" });
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  await vi.waitFor(() => {
    expect(confirm).toHaveProperty("disabled", false);
  });

  await userEvent.setup().click(confirm);

  expect(await screen.findByText("Something went wrong. Try again.")).toBeTruthy();
  expect(screen.queryByText(/Moved \d+ items? to the trash\./)).toBeNull();
});

test("an asset whose usage read is refused shows the refusal under it without Try again and is skipped", async () => {
  const { data } = renderDialog([OFFICE, BANNER], {
    asset_usages: (input) =>
      (input as { asset: string }).asset === BANNER.id
        ? Promise.reject(new AdminError("not_found", 404, "No such asset."))
        : unused(),
    asset_delete: () => Promise.resolve({}),
  });
  const dialog = await screen.findByRole("alertdialog", { name: "Move 2 items to the trash?" });

  expect(await within(dialog).findByText("This item doesn't exist.")).toBeTruthy();
  expect(within(dialog).queryByRole("alert")).toBeNull();
  const confirm = within(dialog).getByRole("button", { name: "Move to trash" });
  expect(confirm).toHaveProperty("disabled", false);

  await userEvent.setup().click(confirm);

  expect(await screen.findByText("Moved 1 item to the trash.")).toBeTruthy();
  expect(
    data.calls
      .filter((call) => call.name === "asset_delete")
      .map((call) => (call.input as { asset: string }).asset),
  ).toEqual([OFFICE.id]);
  expect(usageReads(data)).toBe(2);
});

test("Move to folder keeps the selection it opened with: a reload that empties the selection still moves every asset it opened with", async () => {
  const data = createDataStub({ asset_move: () => Promise.resolve({}) });
  const onMoved = vi.fn();
  const folders = [
    { path: "archive", name: "archive", parent: "", asset_count: 0, folder_count: 0 },
  ];
  const tree = (selection: readonly SelectedAsset[]) => (
    <FormProviders data={data}>
      <MoveAssetsDialog
        open
        assets={selection}
        folders={folders}
        onClose={() => {}}
        onMoved={onMoved}
      />
    </FormProviders>
  );
  const { rerender } = render(tree([OFFICE, BANNER]));
  const user = userEvent.setup();
  const dialog = await screen.findByRole("dialog", { name: "Move to folder" });
  await user.click(within(dialog).getByRole("combobox", { name: "Folder" }));
  await user.click(await screen.findByRole("option", { name: "archive" }));

  // The library reloads while the dialog is open: its selection is of the old rows, so empty.
  rerender(tree([]));
  await user.click(within(dialog).getByRole("button", { name: "Move" }));

  await vi.waitFor(() => {
    expect(onMoved).toHaveBeenCalledTimes(1);
  });
  expect(data.calls.filter((call) => call.name === "asset_move").map((call) => call.input)).toEqual(
    [
      { asset: OFFICE.id, folder: "archive" },
      { asset: BANNER.id, folder: "archive" },
    ],
  );
  expect(await screen.findByText("Moved 2 assets to archive")).toBeTruthy();
});

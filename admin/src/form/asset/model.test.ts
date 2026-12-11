import { expect, test } from "vitest";
import { AdminError } from "../../data/errors";
import { createDataStub } from "../../../tests/stubs/data";
import { createAssetForm, type AssetDoc } from "./model";

/** An image asset at `version` in `folder`, with `credit`. */
function asset(version: number, folder: string, credit: string): AssetDoc {
  return {
    id: "a-office",
    version,
    filename: "office.png",
    folder,
    kind: "image",
    file_type: "png",
    media_type: "image/png",
    size: 983040,
    width: 1600,
    height: 900,
    transformable: true,
    focal_point: { x: 50, y: 50 },
    credit,
    url: "http://localhost:8000/storage/oxleaf-assets/office.png",
    thumbnail_url: null,
    meta: { "demo-en": { alt: "", title: "" } },
    editable_meta_sites: ["demo-en"],
    uploaded_by: { kind: "user", user: "u-ada", name: "Ada Admin" },
    created_at: "2026-11-25T10:00:00Z",
    updated_by: { kind: "user", user: "u-ada", name: "Ada Admin" },
    updated_at: "2026-11-25T10:00:00Z",
  };
}

test("a save whose move fails after the update keeps the update as the base, so the retry only moves", async () => {
  let moves = 0;
  const data = createDataStub({
    asset_update: () => Promise.resolve({ asset: asset(2, "images", "Photo: Ada") }),
    asset_move: () => {
      moves += 1;
      return moves === 1
        ? Promise.reject(new AdminError("internal", 500, "failed"))
        : Promise.resolve({ asset: asset(3, "people", "Photo: Ada") });
    },
  });
  let retry: (() => void) | null = null;
  const form = createAssetForm({
    asset: asset(1, "images", ""),
    data,
    onFailed: (_error, again) => {
      retry = again;
    },
  });
  form.set("credit", "Photo: Ada");
  form.set("folder", "people");

  expect(await form.save()).toBe(false);

  const failed = form.getState();
  expect(failed.baseVersion).toBe(2);
  expect(failed.base.credit).toBe("Photo: Ada");
  expect(failed.base.folder).toBe("images");
  expect(failed.dirty).toBe(true);
  expect(form.asset().version).toBe(2);
  expect(retry).not.toBeNull();

  (retry as unknown as () => void)();
  await expect.poll(() => form.getState().save).toBe("saved");

  expect(data.calls.map((call) => call.name)).toEqual(["asset_update", "asset_move", "asset_move"]);
  expect(data.calls[2]?.input).toEqual({ asset: "a-office", folder: "people" });
  expect(form.getState().baseVersion).toBe(3);
  expect(form.getState().dirty).toBe(false);
  form.destroy();
});

test("a move whose result is later than the next version takes the other save's values as the base", async () => {
  // Paula changed the credit (version 2) after this form loaded version 1; the move, which has
  // no version check, answers with her credit at version 3.
  const data = createDataStub({
    asset_move: () => Promise.resolve({ asset: asset(3, "people", "Photo: Paula") }),
    asset_update: () => Promise.resolve({ asset: asset(4, "people", "Photo: Ada") }),
  });
  const form = createAssetForm({ asset: asset(1, "images", ""), data });
  form.set("folder", "people");

  expect(await form.save()).toBe(true);

  const moved = form.getState();
  expect(moved.values.credit).toBe("Photo: Paula");
  expect(moved.base.credit).toBe("Photo: Paula");
  expect(moved.base.folder).toBe("people");
  expect(moved.baseVersion).toBe(3);
  expect(moved.dirty).toBe(false);

  // An edit of the credit now replaces Paula's value knowingly, on her version.
  form.set("credit", "Photo: Ada");
  expect(await form.save()).toBe(true);
  expect(data.calls[1]?.input).toEqual({
    asset: "a-office",
    base_version: 3,
    credit: "Photo: Ada",
  });
  form.destroy();
});

test("a form edited while a move ran keeps the version before the move, so its next save meets the other save", async () => {
  let finish: (() => void) | null = null;
  const data = createDataStub({
    asset_move: () =>
      new Promise((resolve) => {
        finish = () => {
          resolve({ asset: asset(3, "people", "Photo: Paula") });
        };
      }),
    asset_update: () =>
      Promise.reject(
        new AdminError("stale_version", 409, "stale", {
          current_version: 3,
          actor: null,
          at: null,
        }),
      ),
    asset_get: () => Promise.resolve(asset(3, "people", "Photo: Paula")),
  });
  const form = createAssetForm({ asset: asset(1, "images", ""), data });
  form.set("folder", "people");

  const saving = form.save();
  await expect.poll(() => finish).not.toBeNull();
  form.set("credit", "Photo: Ada");
  (finish as unknown as () => void)();
  expect(await saving).toBe(true);

  const moved = form.getState();
  expect(moved.values.credit).toBe("Photo: Ada");
  expect(moved.base.folder).toBe("people");
  expect(moved.baseVersion).toBe(1);
  expect(moved.dirty).toBe(true);

  expect(await form.save()).toBe(false);
  expect(data.calls[1]?.input).toEqual({
    asset: "a-office",
    base_version: 1,
    credit: "Photo: Ada",
  });
  await expect.poll(() => form.conflict.getState().dialog?.phase).toBe("ready");
  const dialog = form.conflict.getState().dialog;
  expect(dialog?.phase === "ready" ? dialog.view.both : null).toEqual(["credit"]);
  form.destroy();
});

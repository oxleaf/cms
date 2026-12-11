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

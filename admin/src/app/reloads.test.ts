import { expect, test } from "vitest";
import { mergeReloads, reloadAfter } from "./reloads";

/** What the edit screen reloads after `action`. */
function edit(action: string, input: unknown = {}) {
  return reloadAfter(action, input, "leaf.edit", "leaf.edit");
}

test("the reload after an action follows the table of 4.8 for the screen it was dispatched on", () => {
  for (const action of [
    "leaf_update",
    "leaf_publish",
    "leaf_unpublish",
    "leaf_schedule",
    "leaf_unschedule",
    "leaf_disable",
  ]) {
    expect(edit(action)).toEqual(["leaf", "access", "revision_count", "recent_revisions"]);
  }
  expect(edit("leaf_enable", { leaf: "l", site: "demo-nl" })).toEqual([
    "leaf",
    "access",
    "revision_count",
    "recent_revisions",
  ]);
  const copy = ["leaf", "refs", "access", "revision_count", "recent_revisions"];
  expect(edit("leaf_enable", { leaf: "l", site: "demo-nl", start_from: "copy" })).toEqual(copy);
  expect(edit("leaf_translate")).toEqual(copy);
  expect(edit("revision_restore")).toEqual(copy);
  expect(edit("leaf_reorder")).toEqual(["owned_children"]);
  expect(edit("leaf_delete")).toBe("none");
  expect(edit("asset_create")).toBe("all");

  expect(reloadAfter("leaf_create", {}, "leaf.create", "leaf.create")).toBe("none");
  for (const action of ["leaf_move", "leaf_reorder", "leaf_delete"]) {
    expect(reloadAfter(action, {}, "panel", "panel.tree")).toEqual(["root"]);
    expect(reloadAfter(action, {}, "panel", "panel.list")).toBe("all");
  }
  expect(reloadAfter("leaf_publish", {}, "panel", "panel.list")).toBe("all");
  expect(reloadAfter("asset_update", {}, "assets", "assets")).toBe("all");
  expect(reloadAfter("asset_update", {}, "asset.detail", "asset.detail")).toEqual([
    "asset",
    "usages",
  ]);
  expect(reloadAfter("asset_move", {}, "asset.detail", "asset.detail")).toEqual([
    "asset",
    "usages",
  ]);
  expect(reloadAfter("token_revoke", {}, "user.detail", "resource.detail")).toEqual([
    "record",
    "related",
  ]);
  expect(reloadAfter("account_update", {}, "account", "account")).toBe("none");
  expect(reloadAfter("password_change", {}, "account", "account")).toBe("none");
});

test("the reloads of several actions merge into one", () => {
  expect(mergeReloads("none", ["root"])).toEqual(["root"]);
  expect(mergeReloads(["leaf", "access"], "none")).toEqual(["leaf", "access"]);
  expect(mergeReloads(["leaf", "access"], ["access", "refs"])).toEqual(["leaf", "access", "refs"]);
  expect(mergeReloads(["root"], "all")).toBe("all");
  expect(mergeReloads("none", "none")).toBe("none");
});

test("moving the shown asset to the trash reloads nothing: the control goes to the library", () => {
  expect(reloadAfter("asset_delete", { asset: "a" }, "asset.detail", "asset.detail")).toBe("none");
  expect(reloadAfter("asset_delete", { asset: "a" }, "assets", "assets")).toBe("all");
});

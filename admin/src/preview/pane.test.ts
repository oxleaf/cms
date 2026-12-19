import { expect, test } from "vitest";
import { contentTypeOf } from "../data/schema";
import { uxSchema } from "../../tests/ux";
import { previewAvailability } from "./pane";

function type(handle: string) {
  const found = contentTypeOf(uxSchema, handle);
  if (found === null) throw new Error(`no content type ${handle}`);
  return found;
}

test("AC-APREV-01 a page needs a saved leaf and a page of its own or a preview target", () => {
  expect([
    previewAvailability(type("page"), true),
    previewAvailability(type("article"), true),
    previewAvailability(type("menu"), true),
    previewAvailability(type("settings"), true),
    previewAvailability(type("article"), false),
  ]).toEqual(["ok", "ok", "ok", "no-target", "unsaved"]);
});

test("AC-APREV-25 an owned child leaf previews its owner page, a leaf under /_data its target", () => {
  expect([
    previewAvailability(type("settings"), true, "/about/settings"),
    previewAvailability(type("settings"), false, "/about/settings"),
    previewAvailability(type("settings"), true, "/_data/settings"),
    previewAvailability(type("menu"), true, "/_data/main-menu"),
  ]).toEqual(["ok", "unsaved", "no-target", "ok"]);
});

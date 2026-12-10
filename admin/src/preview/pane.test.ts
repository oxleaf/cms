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

import { expect, test } from "vitest";
import { uxSchema } from "../../tests/ux";
import { allowsChild, contentTypeOf, type ContentTypeDescription } from "./schema";

function type(handle: string): ContentTypeDescription {
  const found = contentTypeOf(uxSchema, handle);
  if (found === null) throw new Error(`no content type ${handle}`);
  return found;
}

test("a parent allows the child types it lists, and a page never goes under a leaf without a URL", () => {
  const page = type("page");
  const settings = type("settings");
  // An owned child leaf: a non-routable type that a routable type lists.
  const product = { ...page, children: [...page.children, "settings"] };
  const folder = { ...settings, children: ["page"] };

  expect([
    allowsChild(uxSchema, page, "article"),
    allowsChild(uxSchema, page, "settings"),
    allowsChild(uxSchema, product, "settings"),
    allowsChild(uxSchema, folder, "page"),
    allowsChild(uxSchema, product, "unknown"),
  ]).toEqual([true, false, true, false, false]);
});

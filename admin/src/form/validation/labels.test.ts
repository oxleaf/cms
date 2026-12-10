import { expect, test } from "vitest";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import dutch from "../../i18n/locales/nl.json";
import { id, uxDocument, uxSchema } from "../../../tests/ux";
import type { StoredItem } from "../types";
import { pathLabels } from "./labels";

test("AC-AFORM-19 a field path reads as the labels of its fields and block types", () => {
  setMessages("en", english);
  const about = uxDocument("leaf.about@demo-en").fields;
  const menu = uxDocument("leaf.mainMenu@demo-en").fields;
  const firstItem = (menu["items"] as StoredItem[])[0]?.["_uid"] ?? "";
  const columns = [
    { field: "blocks" },
    { uid: id("uid.aboutColumns") },
    { field: "columns" },
  ] as const;

  expect(pathLabels(columns, uxSchema, "page", "en", about)).toEqual([
    "Blocks",
    "Columns",
    "Columns",
  ]);
  expect(
    pathLabels([{ field: "seo" }, { field: "meta_title" }], uxSchema, "article", "en", about),
  ).toEqual(["SEO", "Meta title"]);
  expect(
    pathLabels(
      [{ field: "items" }, { uid: firstItem }, { field: "link" }],
      uxSchema,
      "menu",
      "en",
      menu,
    ),
  ).toEqual(["Items", "Link"]);
  setMessages("nl", dutch);
  expect(pathLabels(columns, uxSchema, "page", "nl", about)).toEqual([
    "Blokken",
    "Kolommen",
    "Columns",
  ]);
  setMessages("en", english);
});

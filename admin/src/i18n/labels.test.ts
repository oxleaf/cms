import { expect, test } from "vitest";
import snapshot from "../../tests/fixtures/ux-schema.gen.json";
import { pickLabel } from "./index";

type Labels = { en: string } & Partial<Record<string, string>>;

/** The label of a field of a content type in the UX schema snapshot. */
function fieldLabel(contentType: string, field: string): Labels {
  const type = snapshot.schema.content_types.find((entry) => entry.handle === contentType);
  const found = type?.fields.find((entry) => entry.handle === field);
  if (found === undefined) throw new Error(`no field ${contentType}.${field} in the snapshot`);
  return found.label;
}

test("AC-AI18N-07 a schema label falls back to English when the language has none", () => {
  expect(pickLabel({ en: "Title", nl: "Titel" }, "nl")).toBe("Titel");
  expect(pickLabel({ en: "Site name" }, "nl")).toBe("Site name");
  expect(pickLabel({ en: "Title", nl: "" }, "nl")).toBe("Title");
  expect(pickLabel(fieldLabel("article", "title"), "nl")).toBe("Titel");
  expect(pickLabel(fieldLabel("settings", "site_name"), "nl")).toBe("Site name");
});

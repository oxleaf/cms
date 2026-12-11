import { beforeAll, expect, test } from "vitest";
import { createVersionWatcher } from "../data/version";
import { createDataStub } from "../../tests/stubs/data";
import { createLeafForm } from "./model";
import { formatFieldPath } from "./paths";
import { createRefStore } from "./refs";
import { validate } from "./validation";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { id, uxDocument, uxSchema, type DocumentName } from "../../tests/ux";

beforeAll(() => {
  setMessages("en", english);
});

function leafForm(name: DocumentName, refs?: Parameters<typeof createLeafForm>[0]["refs"]) {
  const doc = uxDocument(name);
  return createLeafForm({
    schema: uxSchema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    ...(refs === undefined ? {} : { refs }),
  });
}

test("AC-AFORM-04 keys the schema does not know stay in the values and are left out of the save", () => {
  const doc = uxDocument("leaf.about@demo-en");
  doc.fields["legacy_note"] = "keep";
  const blocks = doc.fields["blocks"] as Record<string, unknown>[];
  const hero = blocks.find((block) => block["_uid"] === id("uid.aboutHero"));
  if (hero === undefined) throw new Error("hero");
  hero["legacy"] = { a: 1 };
  const seo = doc.fields["seo"] as Record<string, unknown>;
  seo["legacy"] = true;
  const snapshot = structuredClone(doc.fields);
  const form = createLeafForm({
    schema: uxSchema,
    contentType: "page",
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: "demo-en",
    leaf: doc.leaf,
  });
  const index = blocks.indexOf(hero);
  form.setValue(`fields.blocks[${String(index)}].heading`, "New");

  const values = form.values.fields;
  expect(values["legacy_note"]).toBe("keep");
  expect((values["blocks"] as Record<string, unknown>[])[index]?.["legacy"]).toEqual({ a: 1 });
  expect((values["seo"] as Record<string, unknown>)["legacy"]).toBe(true);
  const input = form.toSaveInput();
  expect(Object.keys(input.fields)).not.toContain("legacy_note");
  const sent = input.fields["blocks"] as Record<string, unknown>[];
  expect(Object.keys(sent[index] ?? {})).not.toContain("legacy");
  expect(Object.keys(input.fields["seo"] as Record<string, unknown>)).not.toContain("legacy");
  expect(sent[index]?.["heading"]).toBe("New");
  const expected = structuredClone(snapshot);
  delete expected["legacy_note"];
  delete (expected["seo"] as Record<string, unknown>)["legacy"];
  const expectedHero = (expected["blocks"] as Record<string, unknown>[])[index];
  if (expectedHero === undefined) throw new Error("hero");
  delete expectedHero["legacy"];
  expectedHero["heading"] = "New";
  expect(input.fields).toEqual(expected);
  form.destroy();
});

test("while the admin version is stale, the save keeps keys of blocks and list items the description lacks", async () => {
  // A deploy added a field the tab's description does not know; documents read since carry it.
  const watcher = createVersionWatcher("aaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbb");
  watcher.observe("aaaaaaaaaaaaaaaa.cccccccccccccccc");
  const about = uxDocument("leaf.about@demo-en");
  const hero = (about.fields["blocks"] as Record<string, unknown>[])[0];
  if (hero === undefined) throw new Error("hero");
  hero["eyebrow"] = "Written by an agent";
  const menu = uxDocument("leaf.mainMenu@demo-en");
  const item = (menu.fields["items"] as Record<string, unknown>[])[0];
  if (item === undefined) throw new Error("item");
  item["badge"] = "New";
  const data = createDataStub({ leaf_update: () => Promise.resolve({ version: 99 }) });
  const forms = [about, menu].map((doc) =>
    createLeafForm({
      schema: uxSchema,
      contentType: doc.content_type,
      values: { slug: doc.slug ?? "", fields: doc.fields },
      baseVersion: doc.version,
      site: doc.site,
      leaf: doc.leaf,
      data,
      schemaStale: () => watcher.isStale(),
    }),
  );
  const [aboutForm, menuForm] = forms;
  if (aboutForm === undefined || menuForm === undefined) throw new Error("forms");
  aboutForm.setValue("fields.title", "About us, edited");
  menuForm.setValue("fields.items[1].label", "About");

  expect(
    (aboutForm.toSaveInput().fields["blocks"] as Record<string, unknown>[])[0]?.["eyebrow"],
  ).toBe("Written by an agent");
  expect((menuForm.toSaveInput().fields["items"] as Record<string, unknown>[])[0]?.["badge"]).toBe(
    "New",
  );
  expect(await aboutForm.saveNow()).toBe(true);
  expect(await menuForm.saveNow()).toBe(true);
  const sent = data.calls
    .filter((call) => call.name === "leaf_update")
    .map((call) => (call.input as { fields: Record<string, Record<string, unknown>[]> }).fields);
  expect(sent[0]?.["blocks"]?.[0]?.["eyebrow"]).toBe("Written by an agent");
  expect(sent[1]?.["items"]?.[0]?.["badge"]).toBe("New");
  for (const form of forms) form.destroy();
});

test("AC-AFORM-12 typing a value back or reordering keys makes the form clean again", () => {
  const form = leafForm("leaf.helloOxleaf@demo-en");
  form.setValue("fields.title", "X");
  expect(form.dirty).toBe(true);
  form.setValue("fields.title", "Hello Oxleaf");
  expect(form.dirty).toBe(false);
  const seo = form.getValue("fields.seo") as Record<string, unknown>;
  const keys = Object.keys(seo);
  const reversed = Object.fromEntries(
    keys.map((_, index) => keys[keys.length - 1 - index] ?? "").map((key) => [key, seo[key]]),
  );
  expect(Object.keys(reversed)).not.toEqual(Object.keys(seo));
  form.setValue("fields.seo", reversed);
  expect(form.dirty).toBe(false);
  form.destroy();
});

test("AC-AFORM-16 a reference whose summary is null is one publish problem", () => {
  const form = leafForm("leaf.helloOxleaf@demo-en", {
    assets: { [id("asset.heroMountains")]: null },
  });
  const problems = validate(uxSchema, "article", form.values, form.refs);
  const missing = problems.filter((problem) => problem.key === "validation.missingItem");
  expect(missing).toHaveLength(1);
  expect(missing[0]?.tier).toBe("publish");
  expect(formatFieldPath(missing[0]?.path ?? [])).toBe("hero_image");
  expect(problems.filter((problem) => problem.tier === "save")).toEqual([]);
  // The form's own problems agree.
  expect(form.problems.filter((problem) => problem.key === "validation.missingItem")).toHaveLength(
    1,
  );
  expect(
    validate(uxSchema, "article", form.values, createRefStore()).some(
      (p) => p.key === "validation.missingItem",
    ),
  ).toBe(false);
  form.destroy();
});

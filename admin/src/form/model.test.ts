import { beforeAll, expect, test } from "vitest";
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

test("AC-AFORM-04 keys the schema does not know stay in the values and are sent back", () => {
  const doc = uxDocument("leaf.about@demo-en");
  doc.fields["legacy_note"] = "keep";
  const blocks = doc.fields["blocks"] as Record<string, unknown>[];
  const hero = blocks.find((block) => block["_uid"] === id("uid.aboutHero"));
  if (hero === undefined) throw new Error("hero");
  hero["legacy"] = { a: 1 };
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

  const input = form.toSaveInput();
  expect(input.fields["legacy_note"]).toBe("keep");
  const sent = input.fields["blocks"] as Record<string, unknown>[];
  expect(sent[index]?.["legacy"]).toEqual({ a: 1 });
  expect(sent[index]?.["heading"]).toBe("New");
  const expected = structuredClone(snapshot);
  const expectedHero = (expected["blocks"] as Record<string, unknown>[])[index];
  if (expectedHero === undefined) throw new Error("hero");
  expectedHero["heading"] = "New";
  expect(input.fields).toEqual(expected);
  form.destroy();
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

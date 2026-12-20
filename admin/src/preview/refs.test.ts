import { expect, test } from "vitest";
import { id, uxDocument, uxSchema, type DocumentName } from "../../tests/ux";
import { extractReferences } from "./refs";

function referencesOf(name: DocumentName) {
  const doc = uxDocument(name);
  const found = extractReferences(doc.fields, uxSchema, doc.content_type);
  return { leaves: new Set(found.leaves), assets: new Set(found.assets) };
}

test("AC-APREV-09 the references of a document are found at any depth", () => {
  expect(referencesOf("leaf.about@demo-en")).toEqual({
    leaves: new Set([id("leaf.contact")]),
    assets: new Set([id("asset.heroMountains"), id("asset.teamAda")]),
  });
  expect(referencesOf("leaf.helloOxleaf@demo-en")).toEqual({
    leaves: new Set([id("leaf.catProduct"), id("leaf.winterSale")]),
    assets: new Set([id("asset.heroMountains")]),
  });
  expect(referencesOf("leaf.mainMenu@demo-en")).toEqual({
    leaves: new Set([id("leaf.home"), id("leaf.about"), id("leaf.news"), id("leaf.contact")]),
    assets: new Set(),
  });
});

test("AC-APREV-26 the leaves of a full relation are listed as full as well", () => {
  const schema = structuredClone(uxSchema);
  const article = schema.schema.content_types?.find((type) => type.handle === "article");
  const related = article?.fields.find((field) => field.handle === "related");
  if (related === undefined) throw new Error("no article.related");
  (related.options as Record<string, unknown>)["full"] = true;
  const doc = uxDocument("leaf.helloOxleaf@demo-en");

  const found = extractReferences(doc.fields, schema, doc.content_type);

  expect(found.full).toEqual([id("leaf.winterSale")]);
  expect(found.leaves).toContain(id("leaf.winterSale"));
  expect(extractReferences(doc.fields, uxSchema, doc.content_type).full).toEqual([]);
});

test("the poster of an embed is a reference, so the preview can resolve it", () => {
  const schema = structuredClone(uxSchema);
  const article = schema.schema.content_types?.find((type) => type.handle === "article");
  const title = article?.fields.find((field) => field.handle === "title");
  if (article === undefined || title === undefined) throw new Error("no article.title");
  article.fields = [
    ...article.fields,
    { ...title, handle: "video", type: "embed", default: null, options: {} },
  ];
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  doc.fields["video"] = {
    provider: "youtube",
    id: "dQw4w9WgXcQ",
    url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
    title: "Launch",
    poster: { asset: id("asset.teamAda"), source: "custom" },
  };

  const found = extractReferences(doc.fields, schema, doc.content_type);

  expect(found.assets).toContain(id("asset.teamAda"));
  doc.fields["video"] = null;
  expect(extractReferences(doc.fields, schema, doc.content_type).assets).not.toContain(
    id("asset.teamAda"),
  );
});

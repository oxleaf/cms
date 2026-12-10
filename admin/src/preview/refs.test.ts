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

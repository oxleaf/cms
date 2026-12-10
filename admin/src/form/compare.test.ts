import { beforeAll, expect, test } from "vitest";
import { blockOf } from "../data/schema";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { id, uxDocument, uxSchema } from "../../tests/ux";
import { newBlock, moveTo, removeByUid } from "./blocks/ops";
import { compareDocuments } from "./compare";
import { createRefStore } from "./refs";
import type { StoredBlock } from "./types";

beforeAll(() => {
  setMessages("en", english);
});

test("AC-AFORM-33 the compare view aligns blocks by _uid and marks moves by the longest kept order", () => {
  const from = uxDocument("leaf.about@demo-en").fields;
  const to = structuredClone(from);
  let blocks = to["blocks"] as StoredBlock[];
  blocks = moveTo(blocks, id("uid.aboutQuote"), 1);
  blocks = removeByUid(blocks, id("uid.aboutText")).list;
  const quote = blockOf(uxSchema, "quote");
  if (quote === null) throw new Error("quote");
  blocks = [...blocks, newBlock(quote)];
  const hero = blocks.find((block) => block["_uid"] === id("uid.aboutHero"));
  if (hero === undefined) throw new Error("hero");
  hero["heading"] = "About us at Oxleaf";
  to["blocks"] = blocks;
  to["title"] = "About us today";

  const entries = compareDocuments(from, to, uxSchema, "page", createRefStore(), "en");
  const title = entries.find((entry) => entry.field === "title");
  expect(title?.changed).toBe(true);
  if (title?.diff.kind !== "text") throw new Error("title is a text diff");
  const inserted = title.diff.parts
    .filter((part) => part.op === "ins")
    .map((part) => part.text)
    .join("");
  expect(inserted).toContain("today");
  expect(title.diff.parts.some((part) => part.op === "del" && part.text.includes("About"))).toBe(
    false,
  );

  const blocksEntry = entries.find((entry) => entry.field === "blocks");
  if (blocksEntry?.diff.kind !== "blocks") throw new Error("blocks is a blocks diff");
  expect(blocksEntry.diff.rows.map((row) => [row.marker, row.block])).toEqual([
    ["changed", "Hero"],
    ["removed", "Text"],
    ["moved", "Quote"],
    ["same", "Columns"],
    ["same", "Call to action"],
    ["added", "Quote"],
  ]);
  expect(entries.find((entry) => entry.field === "seo")?.changed).toBe(false);
});

test("AC-AFORM-34 texts are word diffs and references show their titles", () => {
  const to = uxDocument("leaf.helloOxleaf@demo-en").fields;
  const from = {
    ...structuredClone(to),
    summary: "Our first article.",
    category: id("leaf.catEngineering"),
  };
  const refs = createRefStore({
    leaves: {
      [id("leaf.catProduct")]: { title: "Product" },
      [id("leaf.catEngineering")]: { title: "Engineering" },
    },
  });

  const entries = compareDocuments(from, to, uxSchema, "article", refs, "en");
  const summary = entries.find((entry) => entry.field === "summary");
  if (summary?.diff.kind !== "text") throw new Error("summary is a text diff");
  for (const part of summary.diff.parts) {
    if (part.op === "del") expect("Our first article.").toContain(part.text);
    if (part.op === "ins") expect("Updated by the content agent.").toContain(part.text);
  }
  expect(summary.diff.parts.some((part) => part.op !== "equal")).toBe(true);
  const category = entries.find((entry) => entry.field === "category");
  expect(category?.diff).toEqual({
    kind: "value",
    label: "Category",
    from: "Engineering",
    to: "Product",
  });
  expect(entries.filter((entry) => entry.changed)).toHaveLength(2);
});

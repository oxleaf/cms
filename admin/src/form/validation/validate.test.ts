import { expect, test } from "vitest";
import { id, uxSchema, vectors } from "../../../tests/ux";
import { createLeafForm } from "../model";
import { formatFieldPath, parseFieldPath } from "../paths";
import { createRefStore } from "../refs";
import { validate } from "./index";

/** A problem as a comparable string: path, key, tier and arguments with sorted keys. */
function signature(problem: {
  path: string;
  key: string;
  tier: string;
  args: Record<string, unknown>;
}): string {
  const args = Object.fromEntries(
    Object.entries(problem.args).sort(([a], [b]) => a.localeCompare(b)),
  );
  return JSON.stringify([problem.path, problem.key, problem.tier, args]);
}

/** Whether `fields` has a value at a field path string (a missing key is no value). */
function hasValueAt(fields: Record<string, unknown>, path: string): boolean {
  let current: unknown = fields;
  for (const segment of parseFieldPath(path)) {
    if ("uid" in segment) {
      if (!Array.isArray(current)) return false;
      current = (current as Record<string, unknown>[]).find((item) => item["_uid"] === segment.uid);
    } else {
      if (typeof current !== "object" || current === null || !(segment.field in current))
        return false;
      current = (current as Record<string, unknown>)[segment.field];
    }
  }
  return current !== undefined;
}

test("AC-AFORM-15 the client validator reports exactly the problems of every validation vector", () => {
  expect(vectors.validation.length).toBe(44);
  let unknownKeys = 0;
  for (const vector of vectors.validation) {
    const values = { slug: vector.slug ?? "", fields: vector.fields };
    const problems = validate(uxSchema, vector.content_type, values, createRefStore());
    const got = problems.map((problem) =>
      signature({ ...problem, path: formatFieldPath(problem.path) }),
    );
    // A key the write refuses as unknown is left out of the save (5.1), so the client reports
    // the other problems and sends none of those keys.
    const unknown = vector.expected.filter((problem) => problem.key === "validation.unknownField");
    const want = vector.expected
      .filter((problem) => problem.key !== "validation.unknownField")
      .map(signature);
    expect([...got].sort(), vector.id).toEqual([...want].sort());
    for (const problem of problems) expect(problem.origin, vector.id).toBe("client");
    if (unknown.length === 0) continue;
    const form = createLeafForm({
      schema: uxSchema,
      contentType: vector.content_type,
      values,
      baseVersion: 1,
      site: "demo-en",
      leaf: "00000000-0000-4000-8000-000000000000",
    });
    const sent = form.toSaveInput().fields;
    for (const problem of unknown) {
      expect(hasValueAt(vector.fields, problem.path), `${vector.id} ${problem.path}`).toBe(true);
      expect(hasValueAt(sent, problem.path), `${vector.id} ${problem.path}`).toBe(false);
    }
    form.destroy();
    unknownKeys += unknown.length;
  }
  expect(unknownKeys).toBeGreaterThan(0);
});

test("a number outside its bounds and a fraction are one range problem each", () => {
  const base = vectors.validation.find((vector) => vector.id === "V09");
  if (base === undefined) throw new Error("V09");
  for (const value of [0, 61, 2.5, "5"]) {
    const problems = validate(
      uxSchema,
      "article",
      { slug: "", fields: { ...base.fields, reading_time: value } },
      createRefStore(),
    );
    expect(problems.map((problem) => problem.key)).toEqual(["validation.intRange"]);
  }
  for (const value of [1, 60, 5, null]) {
    const problems = validate(
      uxSchema,
      "article",
      { slug: "", fields: { ...base.fields, reading_time: value } },
      createRefStore(),
    );
    expect(problems).toEqual([]);
  }
});

test("links, emails and lists follow the server's rules", () => {
  const base = vectors.validation.find((vector) => vector.id === "V09");
  if (base === undefined) throw new Error("V09");
  const keys = (fields: Record<string, unknown>) =>
    validate(
      uxSchema,
      "article",
      { slug: "", fields: { ...base.fields, ...fields } },
      createRefStore(),
    ).map((problem) => problem.key);
  expect(
    keys({ cta: { type: "url", url: "ftp://example.com", new_tab: false, text: null } }),
  ).toEqual(["validation.url"]);
  const page = { type: "page", leaf: id("leaf.about"), new_tab: true };
  expect(keys({ cta: { ...page, suffix: "?tab=1#about" } })).toEqual([]);
  expect(keys({ cta: { ...page, suffix: "/rss.xml" } })).toEqual(["validation.urlSuffix"]);
  expect(keys({ cta: { ...page, suffix: "#" } })).toEqual(["validation.urlSuffix"]);
  expect(keys({ cta: { ...page, new_tab: "yes" } })).toEqual(["validation.type"]);
  expect(keys({ cta: { type: "asset", asset: id("asset.priceList"), new_tab: true } })).toEqual([]);
  expect(keys({ cta: { type: "asset", asset: "/file.pdf" } })).toEqual(["validation.type"]);
  expect(keys({ cta: { type: "url", url: "#intro" } })).toEqual([]);
  expect(keys({ cta: { type: "url", url: "/rss.xml" } })).toEqual(["validation.url"]);
  expect(keys({ cta: { type: "phone", phone: "12ab", text: null } })).toEqual(["validation.phone"]);
  expect(keys({ cta: { type: "phone", phone: "+31 20 123 4567", text: null } })).toEqual([]);
  expect(keys({ author_email: "  ada@oxleaf.test " })).toEqual([]);
  expect(keys({ title: "a\nb" })).toEqual(["validation.singleLine"]);
  expect(keys({ tags: ["news", "nope"] })).toEqual(["validation.option"]);
  expect(keys({ related: ["x"] })).toEqual(["validation.type"]);
  expect(keys({ published_at: "2026-12-03T10:15" })).toEqual(["validation.dateTime"]);
  expect(keys({ published_at: "2026-12-03T10:15:30.750+01:00" })).toEqual([]);
});

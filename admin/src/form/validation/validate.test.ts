import { expect, test } from "vitest";
import { uxSchema, vectors } from "../../../tests/ux";
import { formatFieldPath } from "../paths";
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

test("AC-AFORM-15 the client validator reports exactly the problems of every validation vector", () => {
  expect(vectors.validation.length).toBe(11);
  for (const vector of vectors.validation) {
    const problems = validate(
      uxSchema,
      vector.content_type,
      { slug: vector.slug ?? "", fields: vector.fields },
      createRefStore(),
    );
    const got = problems.map((problem) =>
      signature({ ...problem, path: formatFieldPath(problem.path) }),
    );
    const want = vector.expected.map(signature);
    expect([...got].sort(), vector.id).toEqual([...want].sort());
    for (const problem of problems) expect(problem.origin, vector.id).toBe("client");
  }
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
  expect(keys({ cta: { type: "phone", phone: "12ab", text: null } })).toEqual(["validation.phone"]);
  expect(keys({ cta: { type: "phone", phone: "+31 20 123 4567", text: null } })).toEqual([]);
  expect(keys({ author_email: "  ada@oxleaf.test " })).toEqual([]);
  expect(keys({ title: "a\nb" })).toEqual(["validation.singleLine"]);
  expect(keys({ tags: ["news", "nope"] })).toEqual(["validation.option"]);
  expect(keys({ related: ["x"] })).toEqual(["validation.type"]);
  expect(keys({ published_at: "2026-12-03T10:15" })).toEqual(["validation.dateTime"]);
  expect(keys({ published_at: "2026-12-03T10:15:30.750+01:00" })).toEqual([]);
});

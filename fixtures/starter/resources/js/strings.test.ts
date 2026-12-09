import { describe, expect, test } from "vitest";

import { strings } from "./strings";

const KEYS = [
  "readMore",
  "category.empty",
  "notFound.title",
  "notFound.home",
  "language.switch",
  "published",
];

describe("strings", () => {
  test("AC-STARTER-09 English and Dutch have the same keys, all filled in and all translated", () => {
    const en: Record<string, string> = strings.en;
    const nl: Record<string, string> = strings.nl;

    expect(Object.keys(en).sort()).toEqual([...KEYS].sort());
    expect(Object.keys(nl).sort()).toEqual([...KEYS].sort());
    for (const key of KEYS) {
      expect(en[key]?.trim()).not.toBe("");
      expect(nl[key]?.trim()).not.toBe("");
      expect(nl[key]).not.toBe(en[key]);
    }
  });
});

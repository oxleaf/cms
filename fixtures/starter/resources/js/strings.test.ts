import { describe, expect, test } from "vitest";

import en from "../strings/en.json";
import nl from "../strings/nl.json";

const DEMO_KEYS = [
  "article.published",
  "category.empty",
  "not_found.title",
  "not_found.home",
  "language.switch",
] as const;

describe("strings", () => {
  test("AC-STARTER-09 English and Dutch have the same keys and translate the demo labels", () => {
    expect(Object.keys(nl).sort()).toEqual(Object.keys(en).sort());
    for (const key of DEMO_KEYS) {
      expect(en[key].text.trim()).not.toBe("");
      expect(en[key].description.trim()).not.toBe("");
      expect(nl[key].trim()).not.toBe("");
      expect(nl[key]).not.toBe(en[key].text);
    }
  });
});

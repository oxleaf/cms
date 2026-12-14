import { expect, test } from "vitest";
import { translate, type SiteStrings } from "@oxleaf/core";

const catalogue: SiteStrings = {
  "cta.read": "Read more",
  "cta.hide": "",
  "cart.items": {
    locale: "pl",
    parts: [
      { argument: "who" },
      { text: ": " },
      {
        plural: {
          name: "n",
          cases: {
            "=0": [{ text: "Brak" }],
            one: ["pound", { text: " rzecz" }],
            few: ["pound", { text: " rzeczy" }],
            many: ["pound", { text: " rzeczy!" }],
            other: ["pound", { text: " sztuki" }],
          },
        },
      },
    ],
  },
  "cart.books": {
    locale: "en",
    parts: [
      {
        plural: {
          name: "n",
          cases: {
            one: [{ text: "One" }],
            other: [
              {
                select: {
                  name: "kind",
                  cases: {
                    book: ["pound", { text: " books" }],
                    other: ["pound", { text: " items" }],
                  },
                },
              },
            ],
          },
        },
      },
    ],
  },
};

test("site strings format exact counts and CLDR categories in the message's locale", () => {
  for (const [n, expected] of [
    [0, "Brak"],
    [1, "1 rzecz"],
    [2, "2 rzeczy"],
    [12, "12 rzeczy!"],
    [1.5, "1.5 sztuki"],
  ] as const) {
    expect(translate(catalogue, "cart.items", { who: "Jan", n })).toBe(`Jan: ${expected}`);
  }
  expect(translate(catalogue, "cta.read")).toBe("Read more");
  expect(translate(catalogue, "cta.hide")).toBe("");
  expect(translate(catalogue, "cart.books", { n: 3, kind: "book" })).toBe("3 books");
  expect(translate(catalogue, "cart.books", { n: 4, kind: "constructor" })).toBe("4 items");
});

test("unknown keys and invalid arguments surface as errors instead of fallback copy", () => {
  expect(() => translate(catalogue, "toString")).toThrow("Unknown site string");
  expect(() => translate(undefined, "cta.read")).toThrow("Unknown site string");
  expect(() => translate(catalogue, "cart.items")).toThrow("who");
  expect(() => translate(catalogue, "cart.books", { n: "2" })).toThrow("number");
  expect(() => translate(catalogue, "cart.books", { n: Infinity })).toThrow("number");
});

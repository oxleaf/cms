import { expect, test } from "vitest";
import { blockAttrs, deriveSeo, imageMarkup, sanitizeUrl } from "@oxleaf/core";
import { headCases, urlCases } from "./fixtures/vectors.ts";
import { imageAsset, pdfAsset } from "./fixtures/props.ts";

test("AC-CORE-15 sanitizeUrl gives the expected result of every vector", () => {
  for (const vector of urlCases) {
    expect(sanitizeUrl(vector.url, vector.policy), JSON.stringify(vector)).toBe(vector.expected);
  }
});

test("AC-CORE-16 deriveSeo gives the SEO values of every vector", () => {
  for (const vector of headCases) {
    expect(deriveSeo(vector.input), vector.name).toEqual(vector.seo);
  }
});

test("AC-CORE-22 blockAttrs and imageMarkup", () => {
  const card = imageAsset.transforms["card"]!;

  expect(blockAttrs({ _uid: "u1", _type: "quote" })).toEqual({
    "data-oxleaf-uid": "u1",
    "data-oxleaf-block": "quote",
  });
  expect(imageMarkup(null)).toBeNull();
  expect(imageMarkup(pdfAsset)).toBeNull();
  expect(imageMarkup(imageAsset, { transform: "card", sizes: "100vw" })).toEqual({
    sources: card.sources.slice(0, -1).map((source) => ({ ...source, sizes: "100vw" })),
    img: {
      src: card.src,
      srcset: card.sources[card.sources.length - 1]!.srcset,
      sizes: "100vw",
      width: 600,
      height: 400,
      alt: imageAsset.alt,
      loading: "lazy",
    },
  });
  const original = imageMarkup(imageAsset, { transform: "no-such" });
  expect(original).toEqual({
    sources: [],
    img: { src: imageAsset.url, width: 2400, height: 1600, alt: imageAsset.alt, loading: "lazy" },
  });
  expect(original?.img).not.toHaveProperty("srcset");
});

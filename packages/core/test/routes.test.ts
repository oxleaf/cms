import { expect, test } from "vitest";
import { routeHref } from "@oxleaf/core";
import cases from "../test-vectors/routes.json";

test("AC-CORE-24 route links use the same capture rules as Rust", () => {
  for (const { name, href, pattern, params, expected } of cases) {
    expect(routeHref({ href, route_patterns: { detail: pattern } }, "detail", params), name).toBe(
      expected,
    );
  }
  const leaf = {
    href: "/chair",
    routes: { quote: "/chair/quote" },
    route_patterns: { photo: "p{id:int}" },
  };
  expect(routeHref(leaf, "quote")).toBe("/chair/quote");
  expect(routeHref(leaf, "constructor")).toBeNull();
  expect(routeHref(leaf, "missing")).toBeNull();
  expect(routeHref({ ...leaf, href: null }, "quote")).toBeNull();
  expect(routeHref(leaf, "photo", { id: Number.MAX_SAFE_INTEGER + 1 })).toBeNull();
});

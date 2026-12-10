import { describe, expect, it } from "vitest";

import { addPlace, createUrl } from "./addPlace";

describe("addPlace", () => {
  it("reads a leaf, the data root, or nothing", () => {
    expect(addPlace({ leaf: "l1" })).toEqual({ leaf: "l1" });
    expect(addPlace({ root: "data" })).toEqual({ root: "data" });
    expect(addPlace(null)).toBeNull();
    expect(addPlace("l1")).toBeNull();
    expect(addPlace({ root: "other" })).toBeNull();
  });

  it("builds the create URL without a parent at the data root", () => {
    expect(createUrl("demo-en", "article", { leaf: "l1" })).toBe(
      "/admin/sites/demo-en/leaves/new?type=article&parent=l1",
    );
    expect(createUrl("demo-en", "kitchen", { root: "data" })).toBe(
      "/admin/sites/demo-en/leaves/new?type=kitchen",
    );
  });
});

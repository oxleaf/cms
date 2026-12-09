import { expect, test } from "vitest";

test("AC-VUE-14 the entry exports exactly the seven values", async () => {
  const entry = await import("@oxleaf/vue");

  expect(Object.keys(entry).sort()).toEqual(
    [
      "createOxleaf",
      "useLeaf",
      "useLayoutLeaf",
      "useSite",
      "OxleafBlocks",
      "RichText",
      "OxleafImage",
    ].sort(),
  );
});

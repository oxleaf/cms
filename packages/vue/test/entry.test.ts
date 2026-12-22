import { expect, test } from "vitest";

test("AC-VUE-14 the entry exports exactly the declared values", async () => {
  const entry = await import("@oxleaf/vue");

  expect(Object.keys(entry).sort()).toEqual(
    [
      "createOxleaf",
      "useLeaf",
      "useLayoutLeaf",
      "useSite",
      "useStrings",
      "routeHref",
      "OxleafBlocks",
      "RichText",
      "OxleafImage",
      "OxleafEmbed",
    ].sort(),
  );
});

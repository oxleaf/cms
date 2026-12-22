import { expect, test } from "vitest";

test("AC-REACT-14 the entry exports exactly the declared values", async () => {
  const entry = await import("@oxleaf/react");

  expect(Object.keys(entry).sort()).toEqual(
    [
      "OxleafProvider",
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

test("the Inertia entry exports exactly OxleafInertia and OxleafLink", async () => {
  const entry = await import("@oxleaf/react/inertia");

  expect(Object.keys(entry).sort()).toEqual(["OxleafInertia", "OxleafLink"]);
});

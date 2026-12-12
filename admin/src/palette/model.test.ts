import { expect, test } from "vitest";
import { matches, moveActive, nonEmpty, type PaletteGroup } from "./model";

test("every word of the query starts a word of the name, ignoring case and diacritics", () => {
  expect(matches("Add article", "add art")).toBe(true);
  expect(matches("Add article", "art add")).toBe(true);
  expect(matches("Add article", "add rticle")).toBe(false);
  expect(matches("Audit log", "users")).toBe(false);
  expect(matches("Categorieën", "categorieen")).toBe(true);
  expect(matches("Switch to Brand B", "brand")).toBe(true);
  expect(matches("Anything", "  ")).toBe(true);
});

test("groups keep the palette's order and empty groups are left out", () => {
  const action = { kind: "action" as const, id: "a", label: "Sign out", run: () => {} };
  const panel = { kind: "panel" as const, id: "p", label: "News", site: null, href: "/x" };
  const groups: PaletteGroup[] = [
    { key: "actions", options: [action] },
    { key: "content", options: [] },
    { key: "panels", options: [panel] },
  ];
  expect(nonEmpty(groups).map((group) => group.key)).toEqual(["panels", "actions"]);
});

test("the active option moves within the list and stops at its ends", () => {
  expect(moveActive(0, 1, 3)).toBe(1);
  expect(moveActive(2, 1, 3)).toBe(2);
  expect(moveActive(0, -1, 3)).toBe(0);
  expect(moveActive(0, 1, 0)).toBe(-1);
});

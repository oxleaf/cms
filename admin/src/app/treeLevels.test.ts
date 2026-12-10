import { describe, expect, it } from "vitest";

import { LEVEL_PAGE, appendPage, nextPage, remaining, type Level } from "./treeLevels";

/** `n` rows named from `from` on. */
function rows(from: number, n: number) {
  return Array.from({ length: n }, (_, index) => ({ leaf: `l${String(from + index)}` }));
}

describe("tree levels", () => {
  it("pages a level of 250 children in three reads", () => {
    let level: Level<{ leaf: string }> = { items: rows(0, LEVEL_PAGE), total: 250 };
    expect(remaining(level)).toBe(150);
    expect(nextPage(level)).toBe(2);

    level = appendPage(level, { items: rows(100, 100), total: 250 });
    expect(level.items).toHaveLength(200);
    expect(remaining(level)).toBe(50);
    expect(nextPage(level)).toBe(3);

    level = appendPage(level, { items: rows(200, 50), total: 250 });
    expect(level.items).toHaveLength(250);
    expect(remaining(level)).toBe(0);
  });

  it("keeps each leaf once when a page overlaps what is loaded", () => {
    const level = appendPage(
      { items: rows(0, 100), total: 120 },
      { items: rows(95, 25), total: 120 },
    );
    expect(level.items).toHaveLength(120);
    expect(new Set(level.items.map((row) => row.leaf)).size).toBe(120);
  });
});

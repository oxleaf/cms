/** One row of a tree level, as far as paging needs it. */
export interface LevelRow {
  readonly leaf: string;
}

/** One loaded level of a tree panel: the rows read so far and the size of the whole level. */
export interface Level<T extends LevelRow> {
  readonly items: readonly T[];
  readonly total: number;
}

/** The page size of `tree_list` (actions.md 8.7): a level loads this many children at a time. */
export const LEVEL_PAGE = 100;

/** The prefix of the id of a level's "Show {n} more" item (admin-ux 5.3). */
export const MORE = "more:";

/** The page of `tree_list` that holds a level's next unloaded children. */
export function nextPage(level: Level<LevelRow>): number {
  return Math.floor(level.items.length / LEVEL_PAGE) + 1;
}

/** How many children of a level are not loaded yet. */
export function remaining(level: Level<LevelRow>): number {
  return Math.max(level.total - level.items.length, 0);
}

/** A level with the rows of its next page appended, each leaf once; the page's total wins. */
export function appendPage<T extends LevelRow>(
  level: Level<T>,
  page: { readonly items: readonly T[]; readonly total: number },
): Level<T> {
  const known = new Set(level.items.map((row) => row.leaf));
  return {
    items: [...level.items, ...page.items.filter((row) => !known.has(row.leaf))],
    total: page.total,
  };
}

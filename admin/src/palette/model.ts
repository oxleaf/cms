// What the command palette lists: its groups and options, how a typed query matches a name, and
// how the active option moves.

/** The groups of the palette's listbox, in this order. */
export type GroupKey = "recent" | "content" | "assets" | "panels" | "actions";

export const GROUP_ORDER: readonly GroupKey[] = [
  "recent",
  "content",
  "assets",
  "panels",
  "actions",
];

/** A leaf as the palette shows it: a hit of `leaf_search` or a summary of `ref_summaries`. */
export interface LeafHit {
  leaf: string;
  site: string;
  title: string;
  content_type: string;
  path: string | null;
  status: string;
}

/** An asset as the palette shows it: a row of `asset_list`. */
export interface AssetHit {
  id: string;
  filename: string;
  folder: string;
}

/** One option: where it leads (`href`, which Mod+Enter opens in a new tab) or what it runs. */
export type PaletteOption =
  | { kind: "leaf"; id: string; hit: LeafHit; href: string }
  | { kind: "asset"; id: string; hit: AssetHit; href: string }
  | { kind: "panel"; id: string; label: string; site: string | null; href: string }
  | { kind: "action"; id: string; label: string; run: () => void };

export interface PaletteGroup {
  key: GroupKey;
  options: readonly PaletteOption[];
}

/** Lower case without diacritics, so "categorieen" finds "Categorieën". */
function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

/** The words of a text. */
function words(text: string): string[] {
  return fold(text)
    .split(/[^\p{L}\p{N}]+/u)
    .filter((word) => word !== "");
}

/**
 * Whether a name matches a typed query: every word of the query starts a word of the name ("add
 * art" matches "Add article"). An empty query matches every name.
 */
export function matches(name: string, query: string): boolean {
  const wanted = words(query);
  if (wanted.length === 0) return true;
  const have = words(name);
  return wanted.every((word) => have.some((candidate) => candidate.startsWith(word)));
}

/** The groups with options, in the palette's order. */
export function nonEmpty(groups: readonly PaletteGroup[]): PaletteGroup[] {
  return GROUP_ORDER.flatMap((key) => {
    const group = groups.find((candidate) => candidate.key === key);
    return group === undefined || group.options.length === 0 ? [] : [group];
  });
}

/** The active option after a move by `step` (ArrowDown 1, ArrowUp -1), kept inside the list. */
export function moveActive(active: number, step: number, count: number): number {
  if (count === 0) return -1;
  return Math.max(0, Math.min(count - 1, active + step));
}

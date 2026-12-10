// Which blocks are collapsed: per user's device, leaf, site and blocks field, in `localStorage`.
// Only blocks the user toggled have an entry; the others follow the default.

/** Up to this many blocks a field starts expanded; with more, collapsed. */
const EXPANDED_UP_TO = 10;

/** The storage key of a blocks field: `oxleaf.collapse.{leafId}.{site}.{fieldPath}`. */
export function collapseKey(leaf: string, site: string, fieldPath: string): string {
  return `oxleaf.collapse.${leaf}.${site}.${fieldPath}`;
}

/** The toggled blocks of a field: `_uid` → collapsed. */
export function readCollapse(key: string): Record<string, boolean> {
  try {
    const raw = localStorage.getItem(key);
    if (raw === null) return {};
    const parsed = JSON.parse(raw) as unknown;
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)
      ? (parsed as Record<string, boolean>)
      : {};
  } catch {
    return {};
  }
}

/** Records that the user collapsed or expanded one block. */
export function writeCollapse(
  key: string,
  uid: string,
  collapsed: boolean,
): Record<string, boolean> {
  const state = { ...readCollapse(key), [uid]: collapsed };
  try {
    localStorage.setItem(key, JSON.stringify(state));
  } catch {
    // Storage that is full or blocked: the state lasts until the field unmounts.
  }
  return state;
}

/** Records that the user collapsed or expanded several blocks at once. */
export function writeCollapseMany(
  key: string,
  uids: readonly string[],
  collapsed: boolean,
): Record<string, boolean> {
  const state = { ...readCollapse(key) };
  for (const uid of uids) state[uid] = collapsed;
  try {
    localStorage.setItem(key, JSON.stringify(state));
  } catch {
    // Storage that is full or blocked: the state lasts until the field unmounts.
  }
  return state;
}

/** Whether a block is collapsed: its toggled state, else the default for a field of `count` blocks. */
export function isCollapsed(
  state: Readonly<Record<string, boolean>>,
  uid: string,
  count: number,
): boolean {
  return state[uid] ?? count > EXPANDED_UP_TO;
}

// The preview pane's own state: whether a leaf can be previewed, and the open state and width each
// user's browser remembers.

import type { ContentTypeDescription } from "../data/schema";

/** Whether the "Preview" toggle works: `ok`, a leaf not saved yet, or a type with no page. */
export type PreviewAvailability = "ok" | "unsaved" | "no-target";

/** The device choices of the pane and the layout width each gives the frame; `full` fills it. */
export const DEVICE_WIDTHS = { full: null, desktop: 1280, tablet: 768, mobile: 375 } as const;

export type PreviewDevice = keyof typeof DEVICE_WIDTHS;

export const DEVICES = Object.keys(DEVICE_WIDTHS) as PreviewDevice[];

/** The pane's width, in percent of the area beside the sidebar. */
export const PANE_WIDTH = { min: 25, max: 75, initial: 50, step: 5 } as const;

/** The remembered pane: open or not, and its width. */
export interface PaneState {
  open: boolean;
  width: number;
}

/**
 * The preview of a leaf: a routable type previews its own page; a non-routable leaf in the page tree
 * (an owned child leaf, `path` outside `/_data`) previews the page that owns it; a leaf under
 * `/_data` previews the page of its type's preview target, and one without a target has nothing to
 * show.
 */
export function previewAvailability(
  contentType: Pick<ContentTypeDescription, "routable" | "preview">,
  leafExists: boolean,
  path: string | null = null,
): PreviewAvailability {
  const owned =
    !contentType.routable && path !== null && path !== "/_data" && !path.startsWith("/_data/");
  const target = owned
    ? "owner"
    : (contentType.preview?.target ?? (contentType.routable ? "own" : "none"));
  if (target === "none") return "no-target";
  return leafExists ? "ok" : "unsaved";
}

/** A width clamped to the pane's range, in whole points. */
export function clampWidth(width: number): number {
  if (!Number.isFinite(width)) return PANE_WIDTH.initial;
  return Math.min(PANE_WIDTH.max, Math.max(PANE_WIDTH.min, Math.round(width)));
}

function storageKey(user: string): string {
  return `oxleaf.preview.${user}`;
}

/** The pane a user's browser remembers; closed at the initial width when nothing is stored. */
export function readPaneState(user: string): PaneState {
  try {
    const stored = JSON.parse(localStorage.getItem(storageKey(user)) ?? "null") as unknown;
    if (typeof stored === "object" && stored !== null) {
      const { open, width } = stored as Record<string, unknown>;
      return {
        open: open === true,
        width: clampWidth(typeof width === "number" ? width : PANE_WIDTH.initial),
      };
    }
  } catch {
    // Unreadable storage keeps the defaults.
  }
  return { open: false, width: PANE_WIDTH.initial };
}

/** Remembers the pane for a user. */
export function writePaneState(user: string, state: PaneState): void {
  try {
    localStorage.setItem(
      storageKey(user),
      JSON.stringify({ open: state.open, width: clampWidth(state.width) }),
    );
  } catch {
    // A full or blocked storage forgets the pane.
  }
}

/** The device of a `device` query value; `full` for anything else. */
export function deviceOf(value: string | undefined): PreviewDevice {
  return value !== undefined && Object.hasOwn(DEVICE_WIDTHS, value)
    ? (value as PreviewDevice)
    : "full";
}

// The admin's block clipboard: one copied block in `localStorage`, shared across leaves and sites.

import type { FieldDescription } from "../../data/schema";
import type { StoredBlock } from "../types";
import { cloneWithNewUids } from "./ops";

export const CLIPBOARD_KEY = "oxleaf.blockClipboard";

/** Fired on the window when "Copy" changed the clipboard in this document. */
const CHANGED = "oxleaf:block-clipboard";

/** What "Copy" stores. */
export interface ClipboardEntry {
  type: string;
  block: StoredBlock;
  copied_at: string;
}

/** "Copy": the block with its nested blocks, as it is. */
export function copyBlock(block: StoredBlock, now: Date = new Date()): void {
  const entry: ClipboardEntry = { type: block["_type"], block, copied_at: now.toISOString() };
  try {
    localStorage.setItem(CLIPBOARD_KEY, JSON.stringify(entry));
  } catch {
    // Storage that is full or blocked: nothing is copied.
  }
  if (typeof window !== "undefined") window.dispatchEvent(new Event(CHANGED));
}

/** Calls `listener` when the clipboard changes, here or in another tab. */
export function subscribeClipboard(listener: () => void): () => void {
  const onStorage = (event: StorageEvent) => {
    if (event.key === CLIPBOARD_KEY) listener();
  };
  window.addEventListener(CHANGED, listener);
  window.addEventListener("storage", onStorage);
  return () => {
    window.removeEventListener(CHANGED, listener);
    window.removeEventListener("storage", onStorage);
  };
}

/** The clipboard's stored text, for comparing snapshots. */
export function clipboardSnapshot(): string | null {
  try {
    return localStorage.getItem(CLIPBOARD_KEY);
  } catch {
    return null;
  }
}

/** The copied block, or `null` when there is none or it cannot be read. */
export function readClipboard(): ClipboardEntry | null {
  try {
    const raw = localStorage.getItem(CLIPBOARD_KEY);
    if (raw === null) return null;
    const entry = JSON.parse(raw) as { type?: unknown; block?: unknown };
    if (typeof entry.type !== "string" || typeof entry.block !== "object" || entry.block === null)
      return null;
    return entry as ClipboardEntry;
  } catch {
    return null;
  }
}

/**
 * Whether "Paste block" is possible in a blocks field that holds `count` blocks: the clipboard
 * holds a block whose type the field allows, and the field is below its maximum.
 */
export function canPaste(field: FieldDescription, count: number): boolean {
  const entry = readClipboard();
  if (entry === null) return false;
  const allowed = (field.options["blocks"] as readonly string[] | undefined) ?? [];
  const max = field.options["max"];
  return allowed.includes(entry.type) && (typeof max !== "number" || count < max);
}

/** "Paste block": a copy of the clipboard block with new `_uid`s, or `null` without one. */
export function pasteBlock(): StoredBlock | null {
  const entry = readClipboard();
  return entry === null ? null : cloneWithNewUids(entry.block);
}

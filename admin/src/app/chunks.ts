// The one-reload rule every lazy chunk of the shell follows: a chunk that fails to load (a deploy
// replaced it) reloads the page once; a second failure within the window shows an error instead (the
// crash screen for a view or the chrome, an error toast for the palette and the shortcuts dialog).
// A module of its own, so that the chrome can use it without sharing the view importers.

import { CHUNK_RELOAD_WINDOW_MS } from "../lib/timing";
import type { LocationLike } from "./navigate";

/** The `sessionStorage` key that remembers when the page was last reloaded for a chunk. */
export const CHUNK_RELOAD_KEY = "oxleaf.chunkReload";

/** The chunk could not be loaded and the page will not reload again: show the error. */
export class ChunkLoadError extends Error {}

/** Where the one-reload rule keeps its marker, and the page it reloads. */
export interface ChunkReloadOptions {
  storage: Pick<Storage, "getItem" | "setItem">;
  location: Pick<LocationLike, "reload">;
  now?: () => number;
}

/**
 * The document's own `sessionStorage` and page, read when a chunk fails; the chrome and its
 * overlays load with them, and tests replace `location.reload`.
 */
export const DOCUMENT_PAGE: ChunkReloadOptions = {
  storage: {
    getItem: (key) => window.sessionStorage.getItem(key),
    setItem: (key, value) => {
      window.sessionStorage.setItem(key, value);
    },
  },
  location: {
    reload: () => {
      window.location.reload();
    },
  },
};

/**
 * Imports a chunk with the one-reload rule: an import that rejects with a `TypeError` reloads the
 * page, unless it did so within `CHUNK_RELOAD_WINDOW_MS`; every failure rejects with a
 * `ChunkLoadError`.
 */
export async function loadChunk<T>(
  importer: () => Promise<T>,
  options: ChunkReloadOptions,
): Promise<T> {
  const now = options.now ?? (() => Date.now());
  try {
    return await importer();
  } catch (error) {
    const last = Number(options.storage.getItem(CHUNK_RELOAD_KEY) ?? "");
    if (
      error instanceof TypeError &&
      !(Number.isFinite(last) && now() - last < CHUNK_RELOAD_WINDOW_MS)
    ) {
      options.storage.setItem(CHUNK_RELOAD_KEY, String(now()));
      options.location.reload();
    }
    throw new ChunkLoadError(error instanceof Error ? error.message : String(error));
  }
}

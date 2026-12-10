// The view modules of `src/routes/`, each a lazily loaded chunk. A chunk that fails to load (a
// deploy replaced it) reloads the page once; a second failure within the window shows the crash
// screen instead.

import type { ComponentType } from "react";
import { CHUNK_RELOAD_WINDOW_MS } from "../lib/timing";
import type { LocationLike } from "./navigate";

/** The props every view gets: its screen's props. */
export interface ViewProps {
  props: Record<string, unknown>;
}

export type ViewComponent = ComponentType<ViewProps>;
type ViewModule = { default: ViewComponent };
export type ViewImporters = Readonly<Record<string, () => Promise<ViewModule>>>;

/** The importer of every module of `src/routes/`, by view name. */
export const VIEW_IMPORTERS: ViewImporters = Object.fromEntries(
  Object.entries(import.meta.glob<ViewModule>("../routes/*.tsx")).map(([path, load]) => [
    path.replace(/^\.\.\/routes\//, "").replace(/\.tsx$/, ""),
    load,
  ]),
);

/** The `sessionStorage` key that remembers when the page was last reloaded for a chunk. */
export const CHUNK_RELOAD_KEY = "oxleaf.chunkReload";

/** The view could not be loaded and the page will not reload again: show the crash screen. */
export class ChunkLoadError extends Error {}

export interface ViewLoaderOptions {
  importers?: ViewImporters;
  storage: Pick<Storage, "getItem" | "setItem">;
  location: Pick<LocationLike, "reload">;
  now?: () => number;
}

/** Loads a view by name, with the one-reload rule for chunks that fail to load. */
export function createViewLoader(
  options: ViewLoaderOptions,
): (view: string) => Promise<ViewComponent> {
  const importers = options.importers ?? VIEW_IMPORTERS;
  const now = options.now ?? (() => Date.now());
  return async (view) => {
    const importer = importers[view];
    if (importer === undefined) throw new Error(`There is no view ${view}.`);
    try {
      return (await importer()).default;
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
  };
}

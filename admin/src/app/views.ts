// The view modules of `src/routes/`, each a lazily loaded chunk, loaded with the one-reload rule of
// `./chunks`.

import type { ComponentType } from "react";
import { loadChunk, type ChunkReloadOptions } from "./chunks";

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

export {
  CHUNK_RELOAD_KEY,
  ChunkLoadError,
  DOCUMENT_PAGE,
  loadChunk,
  type ChunkReloadOptions,
} from "./chunks";

export interface ViewLoaderOptions extends ChunkReloadOptions {
  importers?: ViewImporters;
}

/** Loads a view by name, with the one-reload rule for chunks that fail to load. */
export function createViewLoader(
  options: ViewLoaderOptions,
): (view: string) => Promise<ViewComponent> {
  const importers = options.importers ?? VIEW_IMPORTERS;
  return async (view) => {
    const importer = importers[view];
    if (importer === undefined) throw new Error(`There is no view ${view}.`);
    return (await loadChunk(importer, options)).default;
  };
}

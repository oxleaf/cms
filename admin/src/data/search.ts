// The search controller of the command palette: a debounced query whose older response never
// replaces a newer one, because a new keystroke aborts the request in flight.

import { PALETTE_SEARCH_DEBOUNCE_MS } from "../lib/timing";

export interface SearchController {
  /** The query changed. */
  input(query: string): void;
  /** Stops the timer and aborts the request in flight. */
  dispose(): void;
}

export function createSearchController<R>(options: {
  search: (query: string, signal: AbortSignal) => Promise<R>;
  onResults: (query: string, results: R) => void;
  onError?: (query: string, error: unknown) => void;
  debounceMs?: number;
}): SearchController {
  const delay = options.debounceMs ?? PALETTE_SEARCH_DEBOUNCE_MS;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let inFlight: AbortController | undefined;

  const run = (query: string) => {
    inFlight?.abort();
    const controller = new AbortController();
    inFlight = controller;
    options.search(query, controller.signal).then(
      (results) => {
        if (!controller.signal.aborted) options.onResults(query, results);
      },
      (error: unknown) => {
        if (!controller.signal.aborted) options.onError?.(query, error);
      },
    );
  };

  return {
    input(query) {
      if (timer !== undefined) clearTimeout(timer);
      inFlight?.abort();
      timer = setTimeout(() => {
        run(query);
      }, delay);
    },
    dispose() {
      if (timer !== undefined) clearTimeout(timer);
      inFlight?.abort();
    },
  };
}

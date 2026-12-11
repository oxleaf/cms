// The admin-version watcher: a response from another admin version marks the tab stale, and the
// next in-app navigation becomes a full document load.

import { createContext, useContext } from "react";

export interface VersionWatcher {
  /** The version the document booted with. */
  readonly booted: string;
  /** Reads a response's `X-Oxleaf-Admin-Version`; a different value sets the stale flag. */
  observe(version: string | null): void;
  /** Whether a response came from another admin version. */
  isStale(): boolean;
}

export function createVersionWatcher(booted: string): VersionWatcher {
  let stale = false;
  return {
    booted,
    observe(version) {
      if (version !== null && version !== booted) stale = true;
    },
    isStale: () => stale,
  };
}

export const VersionContext = createContext<VersionWatcher | null>(null);

/** The admin-version watcher of the page; `null` outside the app. */
export function useVersionWatcher(): VersionWatcher | null {
  return useContext(VersionContext);
}

// The admin-version watcher: a response from another admin version marks the tab stale, and the
// next in-app navigation becomes a full document load.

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

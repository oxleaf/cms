// How the admin moves between screens: through the router, except when the tab is stale (a response
// came from another admin version), when the next navigation that passes the unsaved-changes guard
// is a full document load.

import type { VersionWatcher } from "../data/version";

export interface NavigateOptions {
  replace?: boolean;
}

/** The parts of `window.location` the admin uses; tests pass a stub. */
export interface LocationLike {
  assign(url: string): void;
  reload(): void;
}

export interface Navigator {
  navigate(to: string, opts?: NavigateOptions): Promise<void>;
  setGuard(guard: (() => Promise<boolean>) | null): void;
}

export function createNavigator(options: {
  watcher: VersionWatcher;
  location: LocationLike;
  /** The router's own in-app navigation. */
  routerNavigate: (to: string, opts: NavigateOptions) => Promise<void>;
}): Navigator {
  let guard: (() => Promise<boolean>) | null = null;
  return {
    async navigate(to, opts = {}) {
      if (guard !== null && !(await guard())) return;
      if (options.watcher.isStale()) {
        options.location.assign(to);
        return;
      }
      await options.routerNavigate(to, opts);
    },
    setGuard(next) {
      guard = next;
    },
  };
}

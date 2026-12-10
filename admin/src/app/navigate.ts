// How the admin moves between screens: through the router, except when the tab is stale (a response
// came from another admin version), when the next navigation that passes the unsaved-changes guard
// is a full document load. A navigation that changes only the query stays on the screen: it asks no
// guard and is never a full load.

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
  /** The path of the current location, without its query. */
  currentPath?: () => string;
}): Navigator {
  let guard: (() => Promise<boolean>) | null = null;
  const samePath = (to: string): boolean =>
    options.currentPath !== undefined &&
    new URL(to, "http://admin.invalid").pathname === options.currentPath();
  return {
    async navigate(to, opts = {}) {
      if (samePath(to)) {
        await options.routerNavigate(to, opts);
        return;
      }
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

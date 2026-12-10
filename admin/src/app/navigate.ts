// How the admin moves between screens: through the router, except when the tab is stale (a response
// came from another admin version), when the next navigation that passes the unsaved-changes guard
// is a full document load. A view-state navigation (the same path, and no query key changed but
// `tab`, `preview` and `device`) stays on the screen: it asks no guard and is never a full load
// (admin-architecture.md 2.8, 5.4).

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
  /**
   * Whether a navigation from `from` to `to` may go ahead: a view-state navigation, no guard, or
   * the guard's "Discard changes". The router's history blocker asks it for browser back and
   * forward.
   */
  mayLeave(from: string, to: string): Promise<boolean>;
}

/** The query keys of a screen's view state (UX 3.2): changing only these keeps the screen. */
export const VIEW_STATE_KEYS: ReadonlySet<string> = new Set(["tab", "preview", "device"]);

const BASE = "http://admin.invalid";

/** Whether `to` keeps the path of `from` and changes no query key but those of the view state. */
export function viewStateOnly(from: string, to: string): boolean {
  const before = new URL(from, BASE);
  const after = new URL(to, BASE);
  if (before.pathname !== after.pathname) return false;
  const names = new Set([...before.searchParams.keys(), ...after.searchParams.keys()]);
  for (const name of names) {
    if (VIEW_STATE_KEYS.has(name)) continue;
    const was = before.searchParams.getAll(name);
    const is = after.searchParams.getAll(name);
    if (was.length !== is.length || was.some((value, index) => value !== is[index])) return false;
  }
  return true;
}

export function createNavigator(options: {
  watcher: VersionWatcher;
  location: LocationLike;
  /** The router's own in-app navigation, which the guard has passed. */
  routerNavigate: (to: string, opts: NavigateOptions) => Promise<void>;
  /** The current location: its path and query. */
  current?: () => string;
}): Navigator {
  let guard: (() => Promise<boolean>) | null = null;
  const keepsScreen = (to: string): boolean =>
    options.current !== undefined && viewStateOnly(options.current(), to);
  return {
    async navigate(to, opts = {}) {
      if (keepsScreen(to)) {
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
    mayLeave(from, to) {
      if (guard === null || viewStateOnly(from, to)) return Promise.resolve(true);
      return guard();
    },
  };
}

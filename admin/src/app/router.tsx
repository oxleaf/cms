// The router of the SPA outcome: TanStack Router with one route per screen, whose loader fetches the
// screen's props through TanStack Query from `/admin/api/screens/{screen}`.

import { QueryClient } from "@tanstack/react-query";
import {
  Outlet,
  createBrowserHistory,
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  redirect,
  type AnyRoute,
  type RouterHistory,
} from "@tanstack/react-router";
import {
  createElement,
  forwardRef,
  useSyncExternalStore,
  type AnchorHTMLAttributes,
  type ReactNode,
} from "react";
import type { Dispatched, ScreenName } from "../data/client";
import { SCREENS } from "../data/contract.gen";
import { AdminError } from "../data/errors";
import type { ScreenFetcher, ScreenResult } from "../data/screens";
import type { VersionWatcher } from "../data/version";
import type { AdminRouter, ScreenState } from "./adminRouter";
import { createNavigator, viewStateOnly, type LocationLike } from "./navigate";
import { useDelayedFlag } from "./pending";
import { mergeReloads, reloadAfter, type Reload } from "./reloads";

export { createBrowserHistory };

/** The defaults of every query: nothing is retried or refetched by itself, nothing is fresh. */
export const QUERY_DEFAULTS = {
  retry: false,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
  staleTime: 0,
  gcTime: 5 * 60 * 1000,
} as const;

/** The router's own options: no preloading, a pending state after 300 ms. */
export const ROUTER_OPTIONS = { defaultPreload: false, defaultPendingMs: 300 } as const;

/** The screens with a form, which are always loaded fresh. */
const FORM_SCREENS: ReadonlySet<string> = new Set([
  "leaf.edit",
  "leaf.create",
  "asset.detail",
  "user.detail",
]);

/** The cached data of one screen load. */
export interface ScreenData {
  screen: ScreenName;
  view: string;
  params: Record<string, string>;
  query: Record<string, string>;
  props: Record<string, unknown>;
}

export function createQueryClient(): QueryClient {
  return new QueryClient({ defaultOptions: { queries: QUERY_DEFAULTS } });
}

/** The route path of a screen path: `/sites/{site}` becomes `sites/$site`. */
export function routePath(path: string): string {
  const trimmed = path.replace(/^\//, "");
  return trimmed === "" ? "/" : trimmed.replace(/\{([A-Za-z]+)\}/g, "$$$1");
}

/** A query string as an object of strings. */
export function parsePlainSearch(search: string): Record<string, string> {
  return Object.fromEntries(new URLSearchParams(search));
}

/** An object of query values as a query string, without empty values: `?page=2` or nothing. */
export function stringifyPlainSearch(search: Record<string, unknown>): string {
  const params = new URLSearchParams();
  for (const [name, value] of Object.entries(search)) {
    if (value === undefined || value === null || value === "") continue;
    params.set(name, typeof value === "string" ? value : JSON.stringify(value));
  }
  const text = params.toString();
  return text === "" ? "" : `?${text}`;
}

/** The query key of a screen load. */
export function screenKey(
  screen: string,
  params: Record<string, string>,
  query: Record<string, string>,
): readonly unknown[] {
  return ["screen", screen, params, query];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * The props of a partial reload merged into the shown ones: at the top level, except for the
 * views `resource.*`, whose `only` names members of `data` (admin-resources.md 5.3), so their
 * `data` is merged one level deep.
 */
export function mergeProps(
  view: string,
  shown: Record<string, unknown>,
  reloaded: Record<string, unknown>,
): Record<string, unknown> {
  const merged = { ...shown, ...reloaded };
  const data = shown["data"];
  const reloadedData = reloaded["data"];
  if (view.startsWith("resource.") && isRecord(data) && isRecord(reloadedData)) {
    merged["data"] = { ...data, ...reloadedData };
  }
  return merged;
}

function stringRecord(value: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (typeof value === "object" && value !== null) {
    for (const [key, entry] of Object.entries(value)) {
      if (entry !== undefined && entry !== null) out[key] = String(entry);
    }
  }
  return out;
}

export interface AppRouterOptions {
  queryClient: QueryClient;
  fetchScreen: ScreenFetcher;
  watcher: VersionWatcher;
  location: LocationLike;
  history?: RouterHistory;
  /** The props of the first page, so the first render makes no screen request. */
  initial?: ScreenData;
  /** The error of the first page, when its load failed on the server. */
  initialError?: { screen: ScreenName | null; error: AdminError };
}

/** The parameters of `/sites/{site}/leaves/{leafId}/revisions/{n}` under `/admin`, or `null`. */
export function revisionsWithNumber(path: string): Record<string, string> | null {
  const match = /^sites\/([^/]+)\/leaves\/([^/]+)\/revisions\/([^/]+)$/.exec(path);
  if (match === null) return null;
  const [, site = "", leafId = "", n = ""] = match;
  return { site, leafId, n };
}

/** The route tree: an `/admin` route with one child per screen and a catch-all for `not_found`. */
export function buildRouteTree(
  load: (
    screen: ScreenName,
    params: Record<string, string>,
    query: Record<string, string>,
  ) => Promise<ScreenData>,
): AnyRoute {
  const root = createRootRoute({ component: Outlet });
  const admin = createRoute({ getParentRoute: () => root, path: "admin", component: Outlet });
  const children = Object.entries(SCREENS)
    .filter(([name]) => name !== "not_found")
    .map(([name, screen]) =>
      createRoute({
        getParentRoute: () => admin,
        path: routePath(screen.path),
        validateSearch: stringRecord,
        loaderDeps: ({ search }) => ({ search }),
        loader: ({ params, deps }) => load(name as ScreenName, stringRecord(params), deps.search),
        component: Outlet,
      }),
    );
  // The revisions screen's second URL, `/revisions/{n}`, is not a row of the screen table of its
  // own: the catch-all route resolves it before it falls back to the not-found screen.
  const notFound = createRoute({
    getParentRoute: () => admin,
    path: "$",
    validateSearch: stringRecord,
    loaderDeps: ({ search }) => ({ search }),
    loader: ({ params, deps }) => {
      const second = revisionsWithNumber(stringRecord(params)["_splat"] ?? "");
      return second === null
        ? load("not_found", {}, {})
        : load("leaf.revisions", second, deps.search);
    },
    component: Outlet,
  });
  return root.addChildren([admin.addChildren([...children, notFound])]);
}

/** The app's router and its adapter. */
export function createAppRouter(options: AppRouterOptions) {
  const { queryClient, fetchScreen } = options;
  let current: ScreenData | null = options.initial ?? null;
  let error: AdminError | null = options.initialError?.error ?? null;
  // The first load of the router is the page the document already holds: it makes no request.
  let firstLoad = options.initial !== undefined || options.initialError !== undefined;
  const listeners = new Set<() => void>();
  const notify = () => {
    for (const listener of listeners) listener();
  };

  const fetchInto = async (
    screen: ScreenName,
    params: Record<string, string>,
    query: Record<string, string>,
  ): Promise<ScreenData> => {
    const result: ScreenResult = await fetchScreen({ screen, params, query });
    if (result.kind === "redirect") {
      // The router throws its redirect itself (a Response, which its loader follows).
      redirect({ href: result.to, replace: result.replace, throw: true });
      throw new Error("redirect did not throw");
    }
    return { screen, view: result.view, params, query, props: result.props };
  };

  if (options.initial !== undefined) {
    const first = options.initial;
    queryClient.setQueryData(screenKey(first.screen, first.params, first.query), first);
  }

  // A screen load or a reload shows its result only while it is the latest: every navigation's
  // load takes the next number, and the result of an older one is dropped. A reload starts only
  // when no navigation is pending, and shows its result only when no navigation and no newer
  // reload started meanwhile.
  let navigations = 0;
  let navigationPending = false;
  let reloads = 0;

  const fetchData = (
    screen: ScreenName,
    params: Record<string, string>,
    query: Record<string, string>,
  ): Promise<ScreenData> =>
    queryClient.query({
      queryKey: screenKey(screen, params, query),
      queryFn: () => fetchInto(screen, params, query),
      gcTime: FORM_SCREENS.has(screen) ? 0 : QUERY_DEFAULTS.gcTime,
    });

  const show = (data: ScreenData, failure: AdminError | null) => {
    current = data;
    error = failure;
    notify();
  };

  /** A failed screen load: the sign-in screen for `unauthenticated`, else the error state. */
  const showFailure = (
    screen: ScreenName,
    params: Record<string, string>,
    query: Record<string, string>,
    failure: AdminError,
  ): ScreenData => {
    if (failure.kind === "unauthenticated") {
      const here = router.history.location;
      options.location.assign(
        `/admin/login?redirect=${encodeURIComponent(here.pathname + here.search)}`,
      );
    }
    const data = { screen, view: "", params, query, props: {} };
    show(data, failure);
    return data;
  };

  const load = async (
    screen: ScreenName,
    params: Record<string, string>,
    query: Record<string, string>,
  ): Promise<ScreenData> => {
    const seq = ++navigations;
    if (firstLoad) {
      firstLoad = false;
      if (current !== null && error === null) return current;
      if (error !== null) {
        current = { screen, view: "", params, query, props: {} };
        notify();
        return current;
      }
    }
    navigationPending = true;
    const latest = () => seq === navigations;
    try {
      const data = await fetchData(screen, params, query);
      if (latest()) show(data, null);
      return data;
    } catch (failure) {
      // A newer navigation owns the screen: an older load neither shows its error nor redirects.
      if (!latest()) return { screen, view: "", params, query, props: {} };
      if (failure instanceof AdminError) return showFailure(screen, params, query, failure);
      throw failure;
    } finally {
      if (latest()) navigationPending = false;
    }
  };

  const router = createRouter({
    routeTree: buildRouteTree(load),
    history: options.history ?? createMemoryHistory(),
    // Query values are plain strings, as the screens endpoint takes them: `?page=2`, never JSON.
    parseSearch: parsePlainSearch,
    stringifySearch: stringifyPlainSearch,
    ...ROUTER_OPTIONS,
  });

  const navigator = createNavigator({
    watcher: options.watcher,
    location: options.location,
    // The navigator asked the guard already, so the history blocker does not ask again.
    routerNavigate: async (to, opts) => {
      await router.navigate({
        href: to,
        replace: opts.replace === true,
        ignoreBlocker: true,
        // Another tab, or the preview opened or closed: the screen stays where it is.
        resetScroll: !viewStateOnly(router.history.location.href, to),
      });
    },
    current: () => router.history.location.href,
  });

  /**
   * Reloads the shown screen: every prop, or the props `only` merged into the shown ones. Quiet (the
   * reload after an action), a failure keeps the screen as it is; otherwise a failed full reload
   * shows the error state ("Try again").
   */
  const refresh = async (only: readonly string[] | undefined, quiet: boolean): Promise<void> => {
    if (current === null || navigationPending) return;
    const { screen, params, query } = current;
    const key = screenKey(screen, params, query);
    const startedAt = navigations;
    const seq = ++reloads;
    const latest = () => startedAt === navigations && seq === reloads;
    const full = only === undefined || error !== null;
    try {
      if (full) {
        await queryClient.invalidateQueries({ queryKey: key, refetchType: "none" });
        const data = await fetchData(screen, params, query);
        if (latest()) show(data, null);
        return;
      }
      const result = await fetchScreen({ screen, params, query, only });
      if (result.kind !== "view" || !latest()) return;
      const previous = queryClient.getQueryData<ScreenData>(key) ?? current;
      const merged = { ...previous, props: mergeProps(result.view, previous.props, result.props) };
      queryClient.setQueryData(key, merged);
      show(merged, error);
    } catch (failure) {
      if (quiet) {
        console.error(failure);
        return;
      }
      if (!latest()) return;
      if (full && failure instanceof AdminError) {
        showFailure(screen, params, query, failure);
        return;
      }
      throw failure;
    }
  };

  const reload = (only?: readonly string[]) => refresh(only, false);

  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };
  let snapshot: ScreenState | null = null;
  let snapshotOf: { data: ScreenData | null; error: AdminError | null } | null = null;
  const getState = (): ScreenState => {
    if (snapshot === null || snapshotOf?.data !== current || snapshotOf.error !== error) {
      snapshotOf = { data: current, error };
      snapshot = {
        screen: current?.screen ?? null,
        view: error === null ? (current?.view ?? null) : null,
        params: current?.params ?? {},
        query: current?.query ?? {},
        props: current?.props ?? {},
        error,
      };
    }
    return snapshot;
  };
  let navigating = false;
  router.subscribe("onBeforeLoad", (event) => {
    // A change of the query alone keeps the screen, its focus and its scroll position: only a
    // navigation to another path shows the next screen's skeleton.
    navigating = event.pathChanged;
    notify();
  });
  router.subscribe("onResolved", () => {
    navigating = false;
    notify();
  });

  const Link = forwardRef<
    HTMLAnchorElement,
    { to: string; children: ReactNode } & AnchorHTMLAttributes<HTMLAnchorElement>
  >(function AdminLink({ to, children, ...rest }, ref) {
    return createElement(
      "a",
      {
        ...rest,
        ref,
        href: to,
        onClick: (event: MouseEvent) => {
          if (
            event.defaultPrevented ||
            event.button !== 0 ||
            event.metaKey ||
            event.ctrlKey ||
            event.shiftKey
          )
            return;
          event.preventDefault();
          void navigator.navigate(to);
        },
      },
      children,
    );
  });

  const screenProps = async (
    screen: ScreenName,
    params: Record<string, string>,
    only: readonly string[],
  ): Promise<Record<string, unknown> | null> => {
    try {
      const result = await fetchScreen({ screen, params, query: {}, only });
      return result.kind === "view" ? result.props : null;
    } catch {
      return null;
    }
  };

  // The guard stands on the router's history blocker too, so a history navigation (browser back
  // and forward) asks it as well (UX 6.1).
  let unblock: (() => void) | null = null;

  const adapter: AdminRouter = {
    navigate: (to, opts) => navigator.navigate(to, opts),
    reload,
    screenProps,
    useScreen: () => useSyncExternalStore(subscribe, getState),
    usePending: () => useDelayedFlag(useSyncExternalStore(subscribe, () => navigating)),
    setGuard: (guard) => {
      navigator.setGuard(guard);
      unblock?.();
      unblock =
        guard === null
          ? null
          : router.history.block({
              blockerFn: async ({ currentLocation, nextLocation }) =>
                !(await navigator.mayLeave(currentLocation.href, nextLocation.href)),
              // The guard's own `beforeunload` handler asks for reloads and closing the tab.
              enableBeforeUnload: false,
            });
    },
    Link,
  };

  /**
   * After successful actions (one, or a batch): every remembered screen is stale, and the current
   * one reloads the props the table of 4.8 names for them, once. A failed reload keeps the screen
   * as it is and never changes an action's outcome.
   */
  const afterDispatch = async (dispatched: readonly Dispatched[]): Promise<void> => {
    try {
      await queryClient.invalidateQueries({ queryKey: ["screen"], refetchType: "none" });
      const shown = current;
      if (shown === null) return;
      const what = dispatched.reduce<Reload>(
        (all, { action, input }) =>
          mergeReloads(all, reloadAfter(action, input, shown.screen, shown.view)),
        "none",
      );
      if (what !== "none") await refresh(what === "all" ? undefined : what, true);
    } catch (failure) {
      console.error(failure);
    }
  };

  return { router, adapter, afterDispatch, load, screen: getState };
}

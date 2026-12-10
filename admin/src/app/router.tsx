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
import type { ScreenName } from "../data/client";
import { SCREENS } from "../data/contract.gen";
import { AdminError } from "../data/errors";
import type { ScreenFetcher, ScreenResult } from "../data/screens";
import type { VersionWatcher } from "../data/version";
import type { AdminRouter, ScreenState } from "./adminRouter";
import { createNavigator, type LocationLike } from "./navigate";
import { useDelayedFlag } from "./pending";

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
      throw redirect({ href: result.to, replace: result.replace });
    }
    return { screen, view: result.view, params, query, props: result.props };
  };

  if (options.initial !== undefined) {
    const first = options.initial;
    queryClient.setQueryData(screenKey(first.screen, first.params, first.query), first);
  }

  const load = async (
    screen: ScreenName,
    params: Record<string, string>,
    query: Record<string, string>,
  ): Promise<ScreenData> => {
    if (firstLoad) {
      firstLoad = false;
      if (current !== null && error === null) return current;
      if (error !== null) {
        current = { screen, view: "", params, query, props: {} };
        notify();
        return current;
      }
    }
    try {
      const data = await queryClient.fetchQuery({
        queryKey: screenKey(screen, params, query),
        queryFn: () => fetchInto(screen, params, query),
        gcTime: FORM_SCREENS.has(screen) ? 0 : QUERY_DEFAULTS.gcTime,
      });
      current = data;
      error = null;
      notify();
      return data;
    } catch (failure) {
      if (failure instanceof AdminError) {
        if (failure.kind === "unauthenticated") {
          const here = router.history.location;
          options.location.assign(
            `/admin/login?redirect=${encodeURIComponent(here.pathname + here.search)}`,
          );
        }
        current = { screen, view: "", params, query, props: {} };
        error = failure;
        notify();
        return current;
      }
      throw failure;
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
    routerNavigate: async (to, opts) => {
      await router.navigate({ href: to, replace: opts.replace === true });
    },
    currentPath: () => router.history.location.pathname,
  });

  const reload = async (only?: readonly string[]) => {
    if (current === null) return;
    const { screen, params, query } = current;
    if (only === undefined || error !== null) {
      await queryClient.invalidateQueries({
        queryKey: screenKey(screen, params, query),
        refetchType: "none",
      });
      await load(screen, params, query);
      return;
    }
    const result = await fetchScreen({ screen, params, query, only });
    if (result.kind !== "view") return;
    const key = screenKey(screen, params, query);
    const previous = queryClient.getQueryData<ScreenData>(key) ?? current;
    const merged = { ...previous, props: { ...previous.props, ...result.props } };
    queryClient.setQueryData(key, merged);
    current = merged;
    notify();
  };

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

  const adapter: AdminRouter = {
    navigate: (to, opts) => navigator.navigate(to, opts),
    reload,
    screenProps,
    useScreen: () => useSyncExternalStore(subscribe, getState),
    usePending: () => useDelayedFlag(useSyncExternalStore(subscribe, () => navigating)),
    setGuard: (guard) => {
      navigator.setGuard(guard);
    },
    Link,
  };

  /** After a successful action: every remembered screen is stale, and the current one reloads. */
  const afterDispatch = async () => {
    await queryClient.invalidateQueries({ queryKey: ["screen"], refetchType: "none" });
    await reload();
  };

  return { router, adapter, afterDispatch, load };
}

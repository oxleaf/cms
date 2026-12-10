import { createMemoryHistory, createRouter, type AnyRoute } from "@tanstack/react-router";
import { expect, test, vi } from "vitest";
import { createDataClient } from "../data/client";
import { SCREENS } from "../data/contract.gen";
import { createScreenFetcher, type ScreenFetcher } from "../data/screens";
import type { Transport } from "../data/transport";
import { createVersionWatcher } from "../data/version";
import { createReauth } from "../state/reauth";
import {
  QUERY_DEFAULTS,
  ROUTER_OPTIONS,
  buildRouteTree,
  createAppRouter,
  createQueryClient,
  screenKey,
} from "./router";

function fullPaths(route: AnyRoute): string[] {
  const children = (route.children ?? []) as AnyRoute[];
  const own = route.isRoot || children.length > 0 ? [] : [route.fullPath as string];
  return [...own, ...children.flatMap(fullPaths)];
}

test("AC-ADATA-33 the route tree has one route per screen of the contract", () => {
  const tree = buildRouteTree(() => Promise.reject(new Error("not loaded")));
  createRouter({ routeTree: tree, history: createMemoryHistory() });
  const paths = fullPaths(tree).filter((path) => path !== "/admin/$");
  const expected = Object.entries(SCREENS)
    .filter(([name]) => name !== "not_found")
    .map(([, screen]) => `/admin${screen.path.replace(/\{([A-Za-z]+)\}/g, "$$$1")}`);

  expect([...paths].sort()).toEqual([...expected].sort());
  expect(ROUTER_OPTIONS).toEqual({ defaultPreload: false, defaultPendingMs: 300 });
  expect(QUERY_DEFAULTS).toMatchObject({ retry: false, refetchOnWindowFocus: false, staleTime: 0 });
  const client = createQueryClient();
  expect(client.getDefaultOptions().queries).toMatchObject({
    retry: false,
    refetchOnWindowFocus: false,
    staleTime: 0,
  });
});

test("AC-ADATA-34 a successful action marks every remembered screen stale and reloads only the current one", async () => {
  const requests: string[] = [];
  const fetchScreen: ScreenFetcher = (request) => {
    requests.push(`${request.screen} ${JSON.stringify(request.params)}`);
    return Promise.resolve({ kind: "view", view: "panel.list", props: { rows: { items: [] } } });
  };
  const queryClient = createQueryClient();
  const watcher = createVersionWatcher("a.b");
  const { router, afterDispatch } = createAppRouter({
    queryClient,
    fetchScreen,
    watcher,
    location: { assign: vi.fn(), reload: vi.fn() },
    history: createMemoryHistory({ initialEntries: ["/admin/sites/demo-en/panels/news"] }),
  });
  await router.load();
  const treeKey = screenKey("panel", { site: "demo-en", panel: "pages" }, {});
  queryClient.setQueryData(treeKey, {
    screen: "panel",
    view: "panel.tree",
    params: {},
    query: {},
    props: { root: {} },
  });
  requests.length = 0;

  const data = createDataClient({
    transport: () =>
      Promise.resolve({
        status: 200,
        adminVersion: "a.b",
        text: JSON.stringify({ data: { version: 2 } }),
      }),
    afterDispatch,
  });
  await data.dispatch("leaf_publish", { leaf: "x", site: "demo-en" } as never);

  expect(queryClient.getQueryState(treeKey)?.isInvalidated).toBe(true);
  expect(requests).toEqual([`panel ${JSON.stringify({ site: "demo-en", panel: "news" })}`]);
});

/** A transport whose every answer is 401 `unauthenticated`. */
const unauthenticatedTransport: Transport = () =>
  Promise.resolve({
    status: 401,
    adminVersion: "a.b",
    text: JSON.stringify({ error: { kind: "unauthenticated", message: "Sign in again." } }),
  });

test("AC-ASTATE-04 a screen load that answers 401 goes to the sign-in screen with the path and query", async () => {
  const location = { assign: vi.fn(), reload: vi.fn() };
  const transport = unauthenticatedTransport;
  const fetchScreen = createScreenFetcher(transport);
  // The app's data client shares the transport; a screen load never opens its dialog.
  const reauth = createReauth({ signIn: () => Promise.reject(new Error("unused")), location });
  createDataClient({ transport, reauth });
  const { router } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen,
    watcher: createVersionWatcher("a.b"),
    location,
    history: createMemoryHistory({ initialEntries: ["/admin/users?q=a"] }),
  });

  await router.load();

  expect(location.assign).toHaveBeenCalledTimes(1);
  expect(location.assign).toHaveBeenCalledWith("/admin/login?redirect=%2Fadmin%2Fusers%3Fq%3Da");
  expect(reauth.getState().opened).toBe(0);
});

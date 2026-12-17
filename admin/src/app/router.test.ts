import { createMemoryHistory, createRouter, type AnyRoute } from "@tanstack/react-router";
import { expect, test, vi } from "vitest";
import { runBulk } from "../data/bulk";
import { createDataClient } from "../data/client";
import { SCREENS } from "../data/contract.gen";
import { AdminError } from "../data/errors";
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

/** A transport whose every action succeeds with `{ version: 2 }`. */
const okTransport: Transport = () =>
  Promise.resolve({
    status: 200,
    adminVersion: "a.b",
    text: JSON.stringify({ data: { version: 2 } }),
  });

const PANEL = "/admin/sites/demo-en/panels";

/** The app on `path` with a screen fetcher that records each request's screen and `only`. */
async function recordingApp(path: string, view: string) {
  const requests: { screen: string; only: readonly string[] | undefined }[] = [];
  let failure: Error | null = null;
  const fetchScreen: ScreenFetcher = (request) => {
    requests.push({ screen: request.screen, only: request.only });
    if (failure !== null) return Promise.reject(failure);
    return Promise.resolve({ kind: "view", view, props: { leaf: { version: 1 } } });
  };
  const app = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen,
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload: vi.fn() },
    history: createMemoryHistory({ initialEntries: [path] }),
  });
  await app.router.load();
  requests.length = 0;
  const data = createDataClient({ transport: okTransport, afterDispatch: app.afterDispatch });
  return {
    ...app,
    data,
    requests,
    failWith: (error: Error) => {
      failure = error;
    },
  };
}

test("a save on the edit screen reloads only the props the table of 4.8 names", async () => {
  const app = await recordingApp("/admin/sites/demo-en/leaves/l1", "leaf.edit");

  await app.data.dispatch("leaf_update", { leaf: "l1", site: "demo-en" } as never);

  expect(app.requests).toEqual([
    { screen: "leaf.edit", only: ["leaf", "access", "revision_count", "recent_revisions"] },
  ]);
});

test("a bulk run reloads the current screen once, after its last item", async () => {
  const app = await recordingApp(`${PANEL}/news`, "panel.list");

  const result = await runBulk(["a", "b", "c"], (leaf) =>
    app.data.dispatch("leaf_publish", { leaf, site: "demo-en" } as never),
  );

  expect(result.succeeded).toEqual(["a", "b", "c"]);
  expect(app.requests).toEqual([{ screen: "panel", only: undefined }]);
});

test("a failed reload after a successful action changes neither the action's result nor the screen", async () => {
  const app = await recordingApp(`${PANEL}/news`, "panel.list");
  const before = app.screen();
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});

  app.failWith(new AdminError("internal", 500, "boom"));
  const first = await app.data.dispatch("leaf_publish", { leaf: "x", site: "demo-en" } as never);
  app.failWith(new TypeError("boom"));
  const second = app.data.dispatch("leaf_publish", { leaf: "x", site: "demo-en" } as never);

  expect(first).toEqual({ version: 2 });
  await expect(second).resolves.toEqual({ version: 2 });
  expect(app.screen().error).toBeNull();
  expect(app.screen().view).toBe("panel.list");
  expect(app.screen().props).toEqual(before.props);
  expect(app.requests).toHaveLength(2);
  // Errors are written to the browser console (admin-architecture.md 11.1).
  expect(logged).toHaveBeenCalledTimes(2);
  logged.mockRestore();
});

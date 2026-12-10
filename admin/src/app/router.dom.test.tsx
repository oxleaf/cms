import { createMemoryHistory } from "@tanstack/react-router";
import { expect, test, vi } from "vitest";
import { createDataClient } from "../data/client";
import type { ScreenFetcher, ScreenResult } from "../data/screens";
import type { Transport } from "../data/transport";
import { createVersionWatcher } from "../data/version";
import { createAppRouter, createQueryClient, screenKey } from "./router";

// In-app navigations need a document: without one, TanStack Router treats itself as a server
// router and `navigate` does nothing. These tests run in the browser.

/** A promise and the function that resolves it. */
function deferred<T>() {
  let settle: ((value: T) => void) | null = null;
  const promise = new Promise<T>((done) => {
    settle = done;
  });
  return {
    promise,
    resolve: (value: T) => {
      settle?.(value);
    },
  };
}

/** A transport whose every action succeeds with `{ version: 2 }`. */
const okTransport: Transport = () =>
  Promise.resolve({
    status: 200,
    adminVersion: "a.b",
    text: JSON.stringify({ data: { version: 2 } }),
  });

const PANEL = "/admin/sites/demo-en/panels";

test("a screen load that finishes after a newer navigation does not replace the newer screen", async () => {
  const slow = deferred<ScreenResult>();
  const requests: string[] = [];
  const fetchScreen: ScreenFetcher = (request) => {
    const panel = request.params["panel"] ?? "";
    requests.push(panel);
    if (panel === "news") return slow.promise;
    return Promise.resolve({ kind: "view", view: "panel.list", props: { panel } });
  };
  const queryClient = createQueryClient();
  const { router, adapter, screen } = createAppRouter({
    queryClient,
    fetchScreen,
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload: vi.fn() },
    history: createMemoryHistory({ initialEntries: [`${PANEL}/categories`] }),
  });
  await router.load();

  void adapter.navigate(`${PANEL}/news`);
  await vi.waitFor(() => {
    expect(requests).toContain("news");
  });
  await adapter.navigate(`${PANEL}/pages`);
  await vi.waitFor(() => {
    expect(screen().params["panel"]).toBe("pages");
  });
  slow.resolve({ kind: "view", view: "panel.list", props: { panel: "news" } });
  // The late load has its data; whatever it does with it runs before the next task.
  await vi.waitFor(() => {
    expect(
      queryClient.getQueryState(screenKey("panel", { site: "demo-en", panel: "news" }, {}))?.status,
    ).toBe("success");
  });
  await new Promise((done) => setTimeout(done, 0));

  expect(screen().params).toEqual({ site: "demo-en", panel: "pages" });
  expect(screen().props).toEqual({ panel: "pages" });
  expect(screen().error).toBeNull();
});

test("the reload after an action that finishes after a navigation does not replace the new screen", async () => {
  const slow = deferred<ScreenResult>();
  let holdNews = false;
  const requests: string[] = [];
  const fetchScreen: ScreenFetcher = (request) => {
    const panel = request.params["panel"] ?? "";
    requests.push(panel);
    if (holdNews && panel === "news") return slow.promise;
    return Promise.resolve({ kind: "view", view: "panel.list", props: { panel } });
  };
  const { router, adapter, afterDispatch, screen } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen,
    watcher: createVersionWatcher("a.b"),
    location: { assign: vi.fn(), reload: vi.fn() },
    history: createMemoryHistory({ initialEntries: [`${PANEL}/news`] }),
  });
  await router.load();
  holdNews = true;
  const data = createDataClient({ transport: okTransport, afterDispatch });

  const dispatching = data.dispatch("leaf_publish", { leaf: "x", site: "demo-en" } as never);
  await vi.waitFor(() => {
    expect(requests.filter((panel) => panel === "news")).toHaveLength(2);
  });
  await adapter.navigate(`${PANEL}/pages`);
  await vi.waitFor(() => {
    expect(screen().params["panel"]).toBe("pages");
  });
  slow.resolve({ kind: "view", view: "panel.list", props: { panel: "news" } });
  await dispatching;

  expect(screen().params).toEqual({ site: "demo-en", panel: "pages" });
  expect(screen().props).toEqual({ panel: "pages" });
});

import { createMemoryHistory } from "@tanstack/react-router";
import { expect, test, vi } from "vitest";
import type { ScreenFetcher } from "../data/screens";
import { createVersionWatcher } from "../data/version";
import { createAppRouter, createQueryClient } from "./router";

const LEAF = "/admin/sites/demo-en/leaves/l1";
const NEWS = "/admin/sites/demo-en/panels/news";
const CREATE = "/admin/sites/demo-en/leaves/new";

const fetchScreen: ScreenFetcher = () =>
  Promise.resolve({ kind: "view", view: "test.view", props: {} });

/** The app's router on `path`, loaded, with a guard that always answers "Stay". */
async function appAt(path: string) {
  const location = { assign: vi.fn(), reload: vi.fn() };
  const watcher = createVersionWatcher("a.b");
  const { router, adapter } = createAppRouter({
    queryClient: createQueryClient(),
    fetchScreen,
    watcher,
    location,
    history: createMemoryHistory({ initialEntries: [path] }),
  });
  await router.load();
  const guard = vi.fn(() => Promise.resolve(false));
  adapter.setGuard(guard);
  const here = () => router.history.location.pathname + router.history.location.search;
  return { adapter, location, watcher, guard, here };
}

test("a navigation that changes only the preview, device or tab asks no guard and is no full load, also on a stale tab", async () => {
  const app = await appAt(LEAF);
  app.watcher.observe("a.c");

  await app.adapter.navigate(`${LEAF}?preview=1`, { replace: true });
  await app.adapter.navigate(`${LEAF}?preview=1&device=mobile&tab=seo`, { replace: true });

  expect(app.guard).not.toHaveBeenCalled();
  expect(app.location.assign).not.toHaveBeenCalled();
  expect(app.here()).toBe(`${LEAF}?preview=1&device=mobile&tab=seo`);
});

test("a navigation within the same path that changes another query key asks the guard first", async () => {
  const create = await appAt(`${CREATE}?type=article&parent=p1`);
  await create.adapter.navigate(`${CREATE}?type=page&parent=p1`);
  expect(create.guard).toHaveBeenCalledTimes(1);
  expect(create.here()).toBe(`${CREATE}?type=article&parent=p1`);

  const edit = await appAt(LEAF);
  await edit.adapter.navigate(`${LEAF}?preview=1&page=2`, { replace: true });
  expect(edit.guard).toHaveBeenCalledTimes(1);
  expect(edit.here()).toBe(LEAF);
});

test("on a stale tab a filter change within the same path is a full load", async () => {
  const app = await appAt(NEWS);
  app.adapter.setGuard(null);
  app.watcher.observe("a.c");

  await app.adapter.navigate(`${NEWS}?q=hello`, { replace: true });

  expect(app.location.assign).toHaveBeenCalledTimes(1);
  expect(app.location.assign).toHaveBeenCalledWith(`${NEWS}?q=hello`);
  expect(app.here()).toBe(NEWS);
});

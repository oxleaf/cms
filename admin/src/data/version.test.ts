import { expect, test, vi } from "vitest";
import { createNavigator } from "../app/navigate";
import { createDataClient } from "./client";
import { createVersionWatcher } from "./version";

test("AC-ABUILD-19 a response from another admin version makes the next navigation a full load", async () => {
  const watcher = createVersionWatcher("aaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbb");
  const location = { assign: vi.fn(), reload: vi.fn() };
  const routerNavigate = vi.fn(() => Promise.resolve());
  const navigator = createNavigator({ watcher, location, routerNavigate });
  const client = createDataClient({
    transport: () =>
      Promise.resolve({
        status: 200,
        adminVersion: "aaaaaaaaaaaaaaaa.cccccccccccccccc",
        text: JSON.stringify({ data: { user: {} } }),
      }),
    onVersion: (version) => {
      watcher.observe(version);
    },
  });

  await client.read("session_get", {});

  expect(location.reload).not.toHaveBeenCalled();
  expect(location.assign).not.toHaveBeenCalled();
  expect(watcher.isStale()).toBe(true);

  await navigator.navigate("/admin/users");

  expect(location.assign).toHaveBeenCalledTimes(1);
  expect(location.assign).toHaveBeenCalledWith("/admin/users");
  expect(routerNavigate).not.toHaveBeenCalled();
});

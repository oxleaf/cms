import { render, screen } from "@testing-library/react";
import { beforeAll, expect, test, vi } from "vitest";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { LazyView, ViewLoaderContext } from "./Shell";
import { createViewLoader } from "./views";

beforeAll(() => {
  setMessages("en", english);
});

test("AC-ABUILD-20 a chunk that fails to load reloads the page once, then shows the crash screen", async () => {
  const items = new Map<string, string>();
  const storage = {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
  };
  const location = { reload: vi.fn() };
  let now = 1_000_000;
  const load = createViewLoader({
    importers: {
      "test.view": () =>
        Promise.reject(new TypeError("Failed to fetch dynamically imported module")),
    },
    storage,
    location,
    now: () => now,
  });

  const first = render(
    <ViewLoaderContext.Provider value={load}>
      <LazyView view="test.view" props={{}} />
    </ViewLoaderContext.Provider>,
  );
  await vi.waitFor(() => {
    expect(location.reload).toHaveBeenCalledTimes(1);
  });
  first.unmount();

  now += 4000;
  render(
    <ViewLoaderContext.Provider value={load}>
      <LazyView view="test.view" props={{}} />
    </ViewLoaderContext.Provider>,
  );
  expect(
    await screen.findByText("Something went wrong. Reload the page to continue."),
  ).toBeTruthy();
  expect(location.reload).toHaveBeenCalledTimes(1);
});

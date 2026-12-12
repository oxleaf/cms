import { act, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createRouterStub } from "../../tests/stubs/router";
import { AdminError } from "../data/errors";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { RouterContext } from "./adminRouter";
import { loadChrome } from "./chromeLoader";
import { ToastProvider } from "../ui/Toast";
import { Shell, ViewLoaderContext, type LoadView } from "./Shell";
import { VIEW_IMPORTERS, type ViewComponent } from "./views";

beforeAll(async () => {
  setMessages("en", english);
  // The document's boot loads the signed-in chrome before its first render; so do these tests.
  await loadChrome();
});

afterEach(() => {
  vi.useRealTimers();
});

const Home: ViewComponent = () => <p>home</p>;
const UsersPlain: ViewComponent = () => <p>users</p>;

function Users() {
  const [text] = useState("the users screen");
  return <p>{text}</p>;
}

/** The real view modules, with the test's own screens beside them. */
function loader(extra: Record<string, ViewComponent>): LoadView {
  return async (view) => {
    const own = extra[view];
    if (own !== undefined) return own;
    const importer = VIEW_IMPORTERS[view];
    if (importer === undefined) throw new Error(`There is no view ${view}.`);
    return (await importer()).default;
  };
}

function mount(stub: ReturnType<typeof createRouterStub>, extra: Record<string, ViewComponent>) {
  // `App` holds the shell inside the toast provider; the user menu reports a failed sign-out there.
  return render(
    <RouterContext.Provider value={stub.router}>
      <ViewLoaderContext.Provider value={loader(extra)}>
        <ToastProvider>
          <Shell />
        </ToastProvider>
      </ViewLoaderContext.Provider>
    </RouterContext.Provider>,
  );
}

test("AC-ABUILD-26 a screen that throws shows error.crash in main while the navigation stays", async () => {
  let throwing = true;
  const Broken: ViewComponent = () => {
    if (throwing) throw new Error("render failed");
    return <p>screen content</p>;
  };
  vi.spyOn(console, "error").mockImplementation(() => {});
  const stub = createRouterStub({ screen: "users", view: "test.broken" });
  mount(stub, { "test.broken": Broken });

  const main = await screen.findByRole("main");
  expect(
    await screen.findByText("Something went wrong. Reload the page to continue."),
  ).toBeTruthy();
  expect(main.textContent).toContain("Something went wrong. Reload the page to continue.");
  expect(screen.getByRole("navigation", { name: "Main" })).toBeTruthy();

  throwing = false;
  await act(() => {
    screen.getByRole("button", { name: "Try again" }).click();
    return Promise.resolve();
  });
  expect(await screen.findByText("screen content")).toBeTruthy();
  expect(screen.queryByText("Something went wrong. Reload the page to continue.")).toBeNull();
});

test("AC-ADATA-40 the next screen's skeleton shows only after 300 ms of a pending navigation", async () => {
  vi.useFakeTimers();
  const stub = createRouterStub({ screen: "home", view: "test.home" });
  const { container } = mount(stub, { "test.home": Home, "test.users": UsersPlain });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });

  act(() => {
    stub.startNavigation("/admin/users");
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(299);
  });
  expect(container.querySelector('[aria-busy="true"]')).toBeNull();

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  const busy = container.querySelector('[aria-busy="true"]');
  expect(busy).not.toBeNull();
  expect(busy?.closest("main")).not.toBeNull();

  act(() => {
    stub.finishNavigation({ screen: "users", view: "test.users" });
  });
  expect(container.querySelector('[aria-busy="true"]')).toBeNull();
});

test("AC-ADATA-41 Try again after a failed load reloads the screen in place", async () => {
  // A full load (location.reload or location.assign) would replace this document and lose the
  // marker; the URL would change with location.assign.
  const marker = Symbol("still the same document");
  (window as unknown as Record<string, unknown>)["oxleafTestMarker"] = marker;
  const href = window.location.href;
  const stub = createRouterStub({
    screen: "users",
    view: null,
    error: new AdminError("internal", 500, "boom"),
  });
  stub.onReload = () => {
    stub.setScreen({ view: "test.users", error: null });
  };
  mount(stub, { "test.users": Users });

  expect(await screen.findByText("Couldn't load this page.")).toBeTruthy();
  await act(() => {
    screen.getByRole("button", { name: "Try again" }).click();
    return Promise.resolve();
  });

  expect(await screen.findByText("the users screen")).toBeTruthy();
  expect(screen.queryByText("Couldn't load this page.")).toBeNull();
  expect(stub.reloads).toHaveLength(1);
  expect((window as unknown as Record<string, unknown>)["oxleafTestMarker"]).toBe(marker);
  expect(window.location.href).toBe(href);
});

function Counter() {
  const [count, setCount] = useState(0);
  return (
    <button
      type="button"
      onClick={() => {
        setCount(count + 1);
      }}
    >
      {`clicked ${String(count)}`}
    </button>
  );
}

test("another screen of the same view mounts the view again, and a change of the query keeps its state", async () => {
  const stub = createRouterStub({
    screen: "panel",
    view: "test.counter",
    params: { site: "demo-en", panel: "pages" },
  });
  mount(stub, { "test.counter": Counter });
  const button = await screen.findByRole("button", { name: "clicked 0" });
  await act(() => {
    button.click();
    return Promise.resolve();
  });
  expect(await screen.findByRole("button", { name: "clicked 1" })).toBeTruthy();

  act(() => {
    stub.setScreen({ query: { q: "team" } });
  });
  expect(await screen.findByRole("button", { name: "clicked 1" })).toBeTruthy();
  // The same parameters in another order (the boot payload's) are the same screen.
  act(() => {
    stub.setScreen({ params: { panel: "pages", site: "demo-en" } });
  });
  expect(await screen.findByRole("button", { name: "clicked 1" })).toBeTruthy();

  act(() => {
    stub.setScreen({ params: { site: "demo-en", panel: "products" }, query: {} });
  });
  expect(await screen.findByRole("button", { name: "clicked 0" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "clicked 1" })).toBeNull();
});

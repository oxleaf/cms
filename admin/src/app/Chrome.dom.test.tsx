// The chunks of the signed-in chrome, the command palette and the shortcuts dialog follow the
// one-reload rule of the views (admin-architecture.md 2.8): a failed import reloads the page once,
// and a failure after that reload shows an error instead of reloading again.

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test, vi, type MockInstance } from "vitest";
import { createRouterStub } from "../../tests/stubs/router";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { ToastProvider, ToastRegion } from "../ui/Toast";
import { RouterContext } from "./adminRouter";
import { OVERLAY_IMPORTERS, type OverlayProps } from "./Chrome";
import { CHROME_CHUNK, loadChrome } from "./chromeLoader";
import { Shell, ViewLoaderContext } from "./Shell";
import { CHUNK_RELOAD_KEY, DOCUMENT_PAGE, type ViewComponent } from "./views";

const CRASH = english["error.crash"];

const Home: ViewComponent = () => <p>home</p>;

/** What a deploy that replaced a chunk makes the browser's dynamic import reject with. */
function missingChunk(): TypeError {
  return new TypeError("Failed to fetch dynamically imported module");
}

let reload: MockInstance<() => void>;

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  window.sessionStorage.removeItem(CHUNK_RELOAD_KEY);
  reload = vi.spyOn(DOCUMENT_PAGE.location, "reload").mockImplementation(() => {});
  vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.sessionStorage.removeItem(CHUNK_RELOAD_KEY);
});

/** The signed-in shell of a document, as `App` holds it. */
function mount() {
  const stub = createRouterStub({ screen: "home", view: "test.home" });
  return render(
    <RouterContext.Provider value={stub.router}>
      <ViewLoaderContext.Provider value={() => Promise.resolve(Home)}>
        <ToastProvider>
          <Shell />
          <ToastRegion />
        </ToastProvider>
      </ViewLoaderContext.Provider>
    </RouterContext.Provider>,
  );
}

// The two chrome checks run first: once the chrome has loaded, the document keeps it.

test("RV-287 a chrome chunk that fails after the reload shows the crash screen without a second reload", async () => {
  const load = vi.spyOn(CHROME_CHUNK, "load").mockRejectedValue(missingChunk());
  // The boot's load reloads the page, and the shell's load in the same document fails as well.
  await expect(loadChrome()).rejects.toThrow();
  expect(reload).toHaveBeenCalledTimes(1);
  mount();
  expect(await screen.findByText(CRASH)).toBeTruthy();
  expect(screen.queryByRole("navigation", { name: "Main" })).toBeNull();
  expect(await screen.findByText("home")).toBeTruthy();
  expect(load).toHaveBeenCalledTimes(2);
  expect(reload).toHaveBeenCalledTimes(1);
});

test("RV-287 a chrome chunk that fails once loads after one reload", async () => {
  vi.spyOn(CHROME_CHUNK, "load").mockRejectedValueOnce(missingChunk());
  await expect(loadChrome()).rejects.toThrow();
  expect(reload).toHaveBeenCalledTimes(1);

  // The reloaded document.
  await loadChrome();
  mount();
  expect(await screen.findByRole("navigation", { name: "Main" })).toBeTruthy();
  expect(screen.queryByText(CRASH)).toBeNull();
  expect(reload).toHaveBeenCalledTimes(1);
});

/** A stand-in for the palette or the shortcuts dialog. */
function FakeOverlay({ open }: OverlayProps) {
  return open ? <div role="dialog" aria-label="Loaded overlay" /> : null;
}

const OVERLAYS = [
  {
    kind: "palette",
    open: async () => {
      await userEvent.click(screen.getByRole("button", { name: /^Search/ }));
    },
  },
  {
    kind: "shortcuts",
    open: () => {
      fireEvent.keyDown(window, { key: "?" });
      return Promise.resolve();
    },
  },
] as const;

test.each(OVERLAYS)(
  "RV-287 the $kind chunk that fails after the reload shows an error toast without a second reload",
  async ({ kind, open }) => {
    await loadChrome();
    vi.spyOn(OVERLAY_IMPORTERS, kind).mockRejectedValue(missingChunk());
    mount();
    await screen.findByRole("navigation", { name: "Main" });

    await open();
    expect(await screen.findByText(CRASH)).toBeTruthy();
    expect(reload).toHaveBeenCalledTimes(1);

    // The reloaded document: the chunk is still missing.
    await open();
    await vi.waitFor(() => {
      expect(screen.getAllByText(CRASH)).toHaveLength(2);
    });
    expect(reload).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog", { name: "Loaded overlay" })).toBeNull();
  },
);

test.each(OVERLAYS)(
  "RV-287 the $kind chunk that fails once opens after one reload",
  async ({ kind, open }) => {
    await loadChrome();
    vi.spyOn(OVERLAY_IMPORTERS, kind)
      .mockRejectedValueOnce(missingChunk())
      .mockResolvedValueOnce({ default: FakeOverlay });
    mount();
    await screen.findByRole("navigation", { name: "Main" });

    await open();
    await vi.waitFor(() => {
      expect(reload).toHaveBeenCalledTimes(1);
    });

    // The reloaded document.
    await open();
    expect(await screen.findByRole("dialog", { name: "Loaded overlay" })).toBeTruthy();
    expect(reload).toHaveBeenCalledTimes(1);
  },
);

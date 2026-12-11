import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createSessionStore, SessionContext } from "../data/session";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub, type RouterStub } from "../../tests/stubs/router";
import { id } from "../../tests/ux";
import View from "../routes/panel.tree";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

/** A row of `tree_list` on the Pages tree of `demo-en`. */
function row(name: string, label: string, parent: string | null, matched?: boolean) {
  return {
    leaf: id(name),
    title: label,
    content_type: "page",
    path: null,
    parent: parent === null ? null : id(parent),
    status: "published",
    has_children: false,
    children_panel: null,
    ...(matched === undefined ? {} : { matched }),
  };
}

const HOME = { ...row("leaf.home", "Home", null), has_children: true };
const ABOUT = row("leaf.about", "About us", "leaf.home");
const SERVICES = row("leaf.services", "Services", "leaf.home");
const CONTACT = row("leaf.contact", "Contact", "leaf.home");

/** The Pages tree as the loader answers it without a search. */
const BROWSE = {
  root: { item: HOME, children: { items: [ABOUT, SERVICES, CONTACT], total: 3 } },
};
/** The Pages tree as the loader answers the search "o": "About us" and "Contact" match, "Services" is hidden. */
const SEARCH_O = {
  root: {
    item: { ...HOME, matched: false },
    children: {
      items: [
        { ...ABOUT, matched: true },
        { ...CONTACT, matched: true },
      ],
      total: 2,
    },
  },
};

/** `paula`'s session: every leaf action in the Pages panel of `demo-en`. */
const SESSION = {
  user: {
    id: id("user.paula"),
    name: "Paula Publisher",
    email: "paula@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: {
    capabilities: [],
    sites: [
      {
        site: "demo-en",
        site_group: "demo",
        capabilities: [],
        leaf_actions: ["view", "edit", "publish", "delete", "move"],
        panels: [{ panel: "pages", leaf_actions: ["view", "edit", "publish", "delete", "move"] }],
      },
    ],
  },
};

/** The current screen's view, as the shell mounts it: the props follow the screen. */
function Screen({ router }: { router: RouterStub }) {
  const current = router.router.useScreen();
  return <View props={current.props} />;
}

function renderTree(props: Record<string, unknown>, query: Record<string, string> = {}) {
  const data = createDataStub();
  const router = createRouterStub({
    screen: "panel",
    view: "panel.tree",
    params: { site: "demo-en", panel: "pages" },
    query,
    props,
  });
  const view = render(
    <FormProviders data={data} router={router.router}>
      <SessionContext.Provider value={createSessionStore(SESSION)}>
        <Screen router={router} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  return { data, router, view };
}

/** The menu item of an item's actions menu, opened with the pointer. */
async function menuItem(item: string, name: string): Promise<HTMLElement> {
  await userEvent.setup().click(screen.getByRole("button", { name: `Actions for ${item}` }));
  const menu = await screen.findByRole("menu", { name: `Actions for ${item}` });
  return within(menu).getByRole("menuitem", { name });
}

/** Lets `count` animation frames pass. */
async function frames(count: number): Promise<void> {
  for (let frame = 0; frame < count; frame += 1) {
    await act(
      () =>
        new Promise<void>((resolve) => {
          requestAnimationFrame(() => {
            resolve();
          });
        }),
    );
  }
}

/**
 * Holds every animation frame until `release`, which runs the held ones. Two real frames pass
 * first, so no frame requested earlier is still pending: it would run the held callbacks with it.
 */
async function holdFrames(): Promise<{ release: () => void }> {
  await frames(2);
  const held = new Map<number, FrameRequestCallback>();
  let next = 0;
  const request = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
    next += 1;
    held.set(next, callback);
    return next;
  });
  const cancel = vi.spyOn(window, "cancelAnimationFrame").mockImplementation((handle) => {
    held.delete(handle);
  });
  return {
    release: () => {
      request.mockRestore();
      cancel.mockRestore();
      act(() => {
        for (const callback of held.values()) callback(performance.now());
      });
      held.clear();
    },
  };
}

function rowTitle(text: string): HTMLElement {
  return within(screen.getByRole("tree", { name: "Pages" })).getByText(text, { exact: true });
}

function pointer(target: EventTarget, type: string, at: { x: number; y: number }): void {
  act(() => {
    target.dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        cancelable: true,
        button: 0,
        pointerId: 1,
        clientX: at.x,
        clientY: at.y,
      }),
    );
  });
}

function centre(element: Element): { x: number; y: number } {
  const box = element.getBoundingClientRect();
  return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
}

/** Starts dragging an item's row by its title: pressed and moved 10 px down. */
function startDrag(text: string): { x: number; y: number } {
  const from = centre(rowTitle(text));
  pointer(rowTitle(text), "pointerdown", from);
  pointer(window, "pointermove", { x: from.x, y: from.y + 10 });
  return from;
}

test("while searching, Move up and Move down are disabled: the siblings the search hides keep their place", async () => {
  renderTree(SEARCH_O, { q: "o" });
  expect(await screen.findByText("2 matches")).toBeTruthy();

  const up = await menuItem("Contact", "Move up");
  expect(up.getAttribute("aria-disabled")).toBe("true");
  await userEvent.keyboard("{Escape}");

  const down = await menuItem("About us", "Move down");
  expect(down.getAttribute("aria-disabled")).toBe("true");
});

test("a row's actions menu opened while the previous one is still closing stays open", async () => {
  renderTree(BROWSE);
  await menuItem("Contact", "Move up");

  // Contact's menu closes, but its popup stays until the next frame: About's menu opens first.
  const held = await holdFrames();
  await userEvent.keyboard("{Escape}");
  await userEvent.setup().click(screen.getByRole("button", { name: "Actions for About us" }));
  held.release();

  await waitFor(() => {
    expect(screen.queryByRole("menu", { name: "Actions for Contact" })).toBeNull();
  });
  await frames(3);
  const trigger = screen.getByRole("button", { name: "Actions for About us" });
  expect(trigger.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("menu", { name: "Actions for About us" })).toBeTruthy();
});

test("the search field follows the URL: a navigation that drops q empties it", async () => {
  const { router } = renderTree(SEARCH_O, { q: "o" });
  const field = screen.getByRole("searchbox", { name: "Search Pages" });
  expect((field as HTMLInputElement).value).toBe("o");

  act(() => {
    router.setScreen({ query: {}, props: BROWSE });
  });

  expect(await screen.findByText("Services")).toBeTruthy();
  expect((field as HTMLInputElement).value).toBe("");
});

test("after a drag that ends away from the rows, the next click on a title opens the leaf", async () => {
  const { router } = renderTree(BROWSE);
  const from = startDrag("Contact");
  const heading = centre(screen.getByRole("heading", { name: "Pages" }));
  pointer(window, "pointermove", heading);
  pointer(window, "pointerup", heading);
  expect(from.y).toBeGreaterThan(0);

  await userEvent.setup().click(rowTitle("Services"));

  expect(router.navigations.at(-1)?.to).toBe(`/admin/sites/demo-en/leaves/${id("leaf.services")}`);
});

test("a cancelled drag ends without a drop: the indicator goes and a later pointerup moves nothing", async () => {
  const { data } = renderTree(BROWSE);
  startDrag("Contact");
  const target = centre(rowTitle("Services"));
  pointer(window, "pointermove", { x: target.x, y: target.y });
  expect(await screen.findByTestId("drop-indicator")).toBeTruthy();

  pointer(window, "pointercancel", target);

  expect(screen.queryByTestId("drop-indicator")).toBeNull();
  pointer(window, "pointerup", target);
  expect(screen.queryByRole("dialog", { name: "Move Contact" })).toBeNull();
  expect(data.calls.filter((call) => call.name === "move_preview")).toHaveLength(0);
});

test("a drag in progress leaves no window listener behind when the view unmounts", () => {
  const { view } = renderTree(BROWSE);
  const types = new Set(["pointermove", "pointerup", "pointercancel"]);
  const added: [string, unknown][] = [];
  const removed: [string, unknown][] = [];
  const add = window.addEventListener.bind(window);
  const remove = window.removeEventListener.bind(window);
  vi.spyOn(window, "addEventListener").mockImplementation((type, listener, options) => {
    if (types.has(type)) added.push([type, listener]);
    add(type, listener, options);
  });
  vi.spyOn(window, "removeEventListener").mockImplementation((type, listener, options) => {
    if (types.has(type)) removed.push([type, listener]);
    remove(type, listener, options);
  });

  startDrag("Contact");
  expect(added.length).toBeGreaterThan(0);
  view.unmount();

  for (const [type, listener] of added) {
    expect(removed.some(([what, fn]) => what === type && fn === listener)).toBe(true);
  }
});

// @vitest-environment jsdom
import { afterEach, describe, expect, test, vi } from "vitest";
import {
  applyPreviewUpdate,
  createPreviewBridge,
  type LeafProps,
  type PreviewBridge,
} from "@oxleaf/core";
import {
  ADMIN_ORIGIN,
  MENU_ID,
  PAGE_ID,
  pageProps,
  pageUpdate,
  withPreview,
} from "./fixtures/props.ts";

interface Frame {
  window: Window;
  parent: { postMessage: ReturnType<typeof vi.fn> };
  scrollTo: ReturnType<typeof vi.fn>;
  state: { scrollX: number; scrollY: number };
}

/** A window inside a frame: its parent is a stub whose `postMessage` is spied. */
function frame(scroll = { scrollX: 0, scrollY: 0 }): Frame {
  const target = new EventTarget();
  const parent = { postMessage: vi.fn() };
  const state = { ...scroll };
  const scrollTo = vi.fn((x: number, y: number) => {
    state.scrollX = x;
    state.scrollY = y;
  });
  Object.defineProperties(target, {
    parent: { value: parent },
    document: { value: document },
    scrollX: { get: () => state.scrollX },
    scrollY: { get: () => state.scrollY },
    scrollTo: { value: scrollTo },
  });
  return { window: target as unknown as Window, parent, scrollTo, state };
}

function message(
  f: Frame,
  data: unknown,
  {
    origin = ADMIN_ORIGIN,
    source = f.parent as unknown,
  }: { origin?: string; source?: unknown } = {},
): void {
  const event = new Event("message");
  Object.defineProperties(event, {
    data: { value: data },
    origin: { value: origin },
    source: { value: source },
  });
  f.window.dispatchEvent(event);
}

function update(seq: number, title = `Title ${seq}`, overrides: Record<string, unknown> = {}) {
  return {
    source: "oxleaf",
    version: 1,
    type: "preview:update",
    leafId: PAGE_ID,
    site: "demo-en",
    seq,
    props: pageUpdate(title),
    ...overrides,
  };
}

const html = () => document.documentElement;
const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function deferred() {
  let resolve!: () => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const ready = {
  source: "oxleaf",
  version: 1,
  type: "preview:ready",
  leafId: PAGE_ID,
  site: "demo-en",
};
const rendered = (seq: number) => ({ source: "oxleaf", version: 1, type: "preview:rendered", seq });

let bridges: PreviewBridge[] = [];

function bridge(
  f: Frame,
  getProps: () => LeafProps | null,
  apply: (next: LeafProps) => void | Promise<void>,
) {
  const created = createPreviewBridge({ getProps, apply, window: f.window });
  bridges.push(created);
  return created;
}

afterEach(() => {
  for (const created of bridges) created.stop();
  bridges = [];
  html().removeAttribute("data-oxleaf-preview");
  html().removeAttribute("data-oxleaf-preview-seq");
  vi.restoreAllMocks();
});

const previewed = withPreview(pageProps, PAGE_ID);

describe("the preview bridge", () => {
  test("AC-PVW-29 start posts the ready message and marks the document", () => {
    const f = frame();
    const b = bridge(f, () => previewed, vi.fn());

    b.start();

    expect(f.parent.postMessage).toHaveBeenCalledTimes(1);
    expect(f.parent.postMessage).toHaveBeenCalledWith(ready, ADMIN_ORIGIN);
    expect(html().getAttribute("data-oxleaf-preview")).toBe("ready");
    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("0");
    expect(b.active).toBe(true);
  });

  test("AC-PVW-30 the bridge stays inactive without client-merge preview or a frame", () => {
    const cases: [Frame, LeafProps][] = [
      [frame(), { ...previewed, preview: null }],
      [frame(), { ...previewed, preview: { ...previewed.preview!, mode: "autosave-reload" } }],
      [frame(), { ...previewed, preview: { ...previewed.preview!, plan: null } }],
    ];
    const inactive = (b: PreviewBridge) => {
      expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
      expect(html().hasAttribute("data-oxleaf-preview-seq")).toBe(false);
      expect(b.active).toBe(false);
    };

    for (const [f, props] of cases) {
      const b = bridge(f, () => props, vi.fn());
      b.start();

      expect(f.parent.postMessage).not.toHaveBeenCalled();
      inactive(b);
    }

    // The global window of the test is not inside a frame: its parent is itself.
    expect(window.parent).toBe(window);
    const post = vi.spyOn(window, "postMessage");
    const b = createPreviewBridge({ getProps: () => previewed, apply: vi.fn() });
    bridges.push(b);
    b.start();

    expect(post).not.toHaveBeenCalled();
    inactive(b);
  });

  test("AC-PVW-31 a suppressed handshake posts nothing and applies nothing", async () => {
    const f = frame();
    const apply = vi.fn();
    const b = bridge(
      f,
      () => ({ ...previewed, preview: { ...previewed.preview!, suppress_ready: true } }),
      apply,
    );

    b.start();
    message(f, update(1));
    await flush();

    expect(f.parent.postMessage).not.toHaveBeenCalled();
    expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
    expect(html().hasAttribute("data-oxleaf-preview-seq")).toBe(false);
    expect(apply).not.toHaveBeenCalled();
  });

  test("AC-PVW-32 messages from elsewhere or for another leaf are ignored", async () => {
    const f = frame();
    const apply = vi.fn();
    const b = bridge(f, () => previewed, apply);
    b.start();

    message(f, update(1), { origin: "https://evil.test" });
    message(f, update(2), { source: { postMessage: vi.fn() } });
    message(f, update(3, "x", { leafId: MENU_ID }));
    message(f, update(4, "x", { site: "demo-nl" }));
    message(f, update(5, "x", { version: 2 }));
    message(f, update(6, "x", { source: "other" }));
    message(f, { ...ready, seq: 7 });
    await flush();

    expect(apply).not.toHaveBeenCalled();
    expect(f.parent.postMessage).toHaveBeenCalledTimes(1);
  });

  test("AC-PVW-33 an update is applied from the base and reported after it rendered", async () => {
    const f = frame();
    const pending = deferred();
    const apply = vi.fn(() => pending.promise);
    const b = bridge(f, () => previewed, apply);
    b.start();
    const sent = update(1, "About us and more");

    message(f, sent);

    expect(apply).toHaveBeenCalledTimes(1);
    expect(apply.mock.calls[0]?.[0]).toEqual(applyPreviewUpdate(previewed, sent.props));
    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("0");
    expect(f.parent.postMessage).toHaveBeenCalledTimes(1);

    pending.resolve();
    await flush();

    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("1");
    expect(f.parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN);
  });

  test("AC-PVW-34 updates whose seq is not above the last one are ignored", async () => {
    const f = frame();
    const apply = vi.fn();
    const b = bridge(f, () => previewed, apply);
    b.start();
    message(f, update(3));
    await flush();
    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("3");

    message(f, update(3));
    message(f, update(2));
    message(f, update(2.5));
    await flush();

    expect(apply).toHaveBeenCalledTimes(1);
    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("3");
  });

  test("AC-PVW-35 updates are applied one at a time, in order", async () => {
    const f = frame();
    const first = deferred();
    const second = deferred();
    const apply = vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const b = bridge(f, () => previewed, apply);
    b.start();
    const two = update(2, "Second");

    message(f, update(1, "First"));
    message(f, two);

    expect(apply).toHaveBeenCalledTimes(1);
    first.resolve();
    await flush();
    expect(apply).toHaveBeenCalledTimes(2);
    expect(apply.mock.calls[1]?.[0]).toEqual(applyPreviewUpdate(previewed, two.props));
    second.resolve();
    await flush();

    const posted = f.parent.postMessage.mock.calls.map((call) => call[0]);
    expect(posted.slice(1)).toEqual([rendered(1), rendered(2)]);
  });

  test("AC-PVW-36 a scroll position the render moved is put back before the report", async () => {
    const moved = frame({ scrollX: 0, scrollY: 2000 });
    const kept = frame({ scrollX: 0, scrollY: 2000 });
    const order: string[] = [];
    moved.scrollTo.mockImplementation((x: number, y: number) => {
      order.push("scrollTo");
      moved.state.scrollX = x;
      moved.state.scrollY = y;
    });
    moved.parent.postMessage.mockImplementation((data: { type: string }) => order.push(data.type));
    bridge(
      moved,
      () => previewed,
      () => {
        moved.state.scrollY = 0;
      },
    ).start();
    bridge(kept, () => previewed, vi.fn()).start();

    message(moved, update(1));
    message(kept, update(1));
    await flush();

    expect(moved.scrollTo).toHaveBeenCalledTimes(1);
    expect(moved.scrollTo).toHaveBeenCalledWith(0, 2000);
    expect(order).toEqual(["preview:ready", "scrollTo", "preview:rendered"]);
    expect(kept.scrollTo).not.toHaveBeenCalled();
    expect(kept.parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN);
  });

  test("AC-PVW-37 an update that fails is logged and the next one still renders", async () => {
    const f = frame();
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const apply = vi
      .fn()
      .mockRejectedValueOnce(new Error("render failed"))
      .mockResolvedValueOnce(undefined);
    bridge(f, () => previewed, apply).start();

    message(f, update(1));
    message(f, update(2));
    await flush();

    expect(error).toHaveBeenCalledTimes(1);
    const posted = f.parent.postMessage.mock.calls.map((call) => call[0]);
    expect(posted).not.toContainEqual(rendered(1));
    expect(posted).toContainEqual(rendered(2));
    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("2");
  });

  test("AC-PVW-38 sync follows the page: inactive without preview, ready again for another leaf", async () => {
    const f = frame();
    let props: LeafProps = previewed;
    const apply = vi.fn();
    const b = bridge(f, () => props, apply);
    b.start();

    props = pageProps;
    b.sync();
    message(f, update(1));
    await flush();

    expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
    expect(html().hasAttribute("data-oxleaf-preview-seq")).toBe(false);
    expect(b.active).toBe(false);
    expect(apply).not.toHaveBeenCalled();

    props = withPreview(pageProps, MENU_ID);
    b.sync();

    expect(f.parent.postMessage).toHaveBeenLastCalledWith(
      { ...ready, leafId: MENU_ID },
      ADMIN_ORIGIN,
    );
    expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("0");
  });

  test("AC-PVW-39 stop removes the attributes and ignores later updates", async () => {
    const f = frame();
    const apply = vi.fn();
    const b = bridge(f, () => previewed, apply);
    b.start();
    message(f, update(1));
    await flush();

    b.stop();
    message(f, update(2));
    await flush();

    expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
    expect(html().hasAttribute("data-oxleaf-preview-seq")).toBe(false);
    expect(apply).toHaveBeenCalledTimes(1);
  });
});

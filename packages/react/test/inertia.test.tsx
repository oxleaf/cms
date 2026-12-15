// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useState, type ComponentType } from "react";
import { createRoot, type Root } from "react-dom/client";
import type {
  LeafProps,
  LinkValue,
  NotFoundProps,
  RichTextDoc,
  RichTextTreeNode,
} from "@oxleaf/react";
import {
  ADMIN_ORIGIN,
  MENU_ID,
  ORIGIN,
  PAGE_ID,
  menuUpdate,
  notFoundProps,
  pageProps,
  pageUpdate,
  pdfAsset,
  withPreview,
} from "../../core/test/fixtures/props.ts";

// The updates come from Inertia's router and the preview bridge, as in a browser: React schedules
// them itself and the tests wait for the DOM.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = false;

/**
 * A fresh instance of the Inertia adapter, the Oxleaf packages and the fixture pages. The adapter
 * initialises its router once per module instance, with the first app's page and resolver, so
 * every test loads its own.
 */
async function load() {
  vi.resetModules();
  const inertia = await import("@inertiajs/react");
  const oxleaf = await import("@oxleaf/react");
  const entry = await import("@oxleaf/react/inertia");
  const { Page } = await import("./fixtures/page.tsx");
  const { blocks } = await import("./fixtures/components.tsx");
  return { ...inertia, ...oxleaf, ...entry, Page, blocks };
}

type Kit = Awaited<ReturnType<typeof load>>;

const parent = { postMessage: vi.fn() };
let root: Root | null = null;
let response: Record<string, unknown> | null = null;
let status = 200;

/** Answers every Inertia request with the page object in `response` and the status in `status`. */
const http = {
  request: vi.fn(async () => ({
    status,
    data: JSON.stringify(response),
    headers: { "x-inertia": "true", "content-type": "application/json" },
  })),
};

function pageObject(props: LeafProps | NotFoundProps, url = "/about", component = "Page") {
  return {
    component,
    props: {
      oxleaf: props,
      errors: {},
      oxleafStrings: { "nav.home": props.site.locale === "nl" ? "Start" : "Home" },
    },
    url,
    version: "1",
    clearHistory: false,
    encryptHistory: false,
  };
}

/** Creates the Inertia app on `props`, wrapped in `OxleafInertia`, and waits for its first render. */
async function start(
  t: Kit,
  props: LeafProps | NotFoundProps,
  pages: ComponentType | Record<string, ComponentType>,
  options: { frame?: boolean; component?: string } = {},
): Promise<void> {
  if (options.frame) Object.defineProperty(window, "parent", { value: parent, configurable: true });
  document.body.innerHTML = '<div id="app"></div>';
  const resolve = (name: string) =>
    (typeof pages === "function" ? pages : pages[name]) as ComponentType;
  await t.createInertiaApp({
    page: pageObject(props, "/about", options.component ?? "Page"),
    http,
    resolve: resolve as never,
    setup({ el, App, props: appProps }) {
      root = createRoot(el);
      root.render(
        <t.OxleafInertia initialPage={appProps.initialPage} blocks={t.blocks}>
          <App {...appProps} />
        </t.OxleafInertia>,
      );
    },
  } as never);
  await vi.waitFor(() => expect(document.querySelector("#app")?.childElementCount).toBe(1));
  // The bridge starts in an effect after the first commit.
  await settle();
}

function settle(ms = 20): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** A `message` event from the admin's frame parent. */
function send(data: unknown): void {
  const event = new Event("message");
  Object.defineProperties(event, {
    data: { value: data },
    origin: { value: ADMIN_ORIGIN },
    source: { value: parent },
  });
  window.dispatchEvent(event);
}

function update(leafId: string, seq: number, props: unknown) {
  return {
    source: "oxleaf",
    version: 1,
    type: "preview:update",
    leafId,
    site: "demo-en",
    seq,
    props,
  };
}

const posted = () =>
  parent.postMessage.mock.calls.map((call) => call[0] as { type: string; seq?: number });
const html = () => document.documentElement;
const h1 = () => document.querySelector("h1")?.textContent;
const rendered = (seq: number) => ({ source: "oxleaf", version: 1, type: "preview:rendered", seq });

// An anchor that a test clicks must not make jsdom navigate.
document.addEventListener("click", (event) => event.preventDefault());

beforeEach(() => {
  parent.postMessage.mockClear();
  http.request.mockClear();
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
});

afterEach(() => {
  root?.unmount();
  root = null;
  response = null;
  status = 200;
  Object.defineProperty(window, "parent", { value: window, configurable: true });
  html().removeAttribute("data-oxleaf-preview");
  html().removeAttribute("data-oxleaf-preview-seq");
  html().removeAttribute("lang");
  vi.restoreAllMocks();
});

test("AC-INERTIA-13 outside preview the page reads its leaf and the bridge stays silent", async () => {
  const t = await load();
  const post = vi.spyOn(window, "postMessage");

  await start(t, pageProps, t.Page);

  expect(h1()).toBe("About us");
  expect(post).not.toHaveBeenCalled();
  expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
});

test("AC-INERTIA-14 in the preview frame an update re-renders the page and is reported", async () => {
  const t = await load();
  await start(t, withPreview(pageProps, PAGE_ID), t.Page, { frame: true });
  expect(posted()).toEqual([
    { source: "oxleaf", version: 1, type: "preview:ready", leafId: PAGE_ID, site: "demo-en" },
  ]);
  expect(parent.postMessage.mock.calls[0]?.[1]).toBe(ADMIN_ORIGIN);

  send(update(PAGE_ID, 1, pageUpdate("About us and more")));

  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );
  expect(h1()).toBe("About us and more");
  expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("1");
  expect(posted().map((message) => message.type)).toEqual(["preview:ready", "preview:rendered"]);
});

test("AC-INERTIA-15 an update of the menu re-renders the layout, not the page", async () => {
  const t = await load();
  await start(t, withPreview(pageProps, MENU_ID), t.Page, { frame: true });
  expect(document.querySelector("nav a")?.textContent).toBe("Home");

  send(update(MENU_ID, 1, menuUpdate("Start", "Contact")));

  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );
  expect(document.querySelector("nav a")?.textContent).toBe("Start");
  expect(h1()).toBe("About us");
});

test("AC-INERTIA-16 OxleafLink visits paths with Inertia and leaves other links to the browser", async () => {
  const t = await load();
  const visit = vi.spyOn(t.router, "visit").mockImplementation(() => {});
  const { OxleafLink } = t;
  const pageLink = {
    type: "page",
    leaf: pageProps.leaf,
    href: "/about",
    new_tab: true,
    text: null,
  } as const;
  const overrides = { className: "cta", target: "_self", rel: "opener" };
  function Links() {
    return (
      <div>
        <p id="path">
          <OxleafLink href="/contact" className="cta" aria-label="Contact">
            Go
          </OxleafLink>
        </p>
        <p id="url">
          <OxleafLink href="https://example.com/x">Go</OxleafLink>
        </p>
        <p id="tab">
          <OxleafLink href="/contact" newTab>
            Go
          </OxleafLink>
        </p>
        <p id="none">
          <OxleafLink href={null}>Go</OxleafLink>
        </p>
        <p id="empty">
          <OxleafLink href="" className="unused">
            Go
          </OxleafLink>
        </p>
        <p id="field">
          <OxleafLink link={pageLink} {...overrides}>
            Go
          </OxleafLink>
        </p>
        <p id="remote">
          <OxleafLink href="//other.example/x">Go</OxleafLink>
        </p>
        <p id="backslash">
          <OxleafLink href={"/\\other.example/x"}>Go</OxleafLink>
        </p>
        <p id="file">
          <OxleafLink
            link={{ type: "asset", href: "/file.pdf", text: null, asset: pdfAsset, new_tab: false }}
            download={pdfAsset.filename}
          >
            Download
          </OxleafLink>
        </p>
      </div>
    );
  }
  await start(t, pageProps, Links);
  const anchor = (id: string) => document.querySelector(`#${id} a`) as HTMLAnchorElement | null;

  expect(anchor("path")?.getAttribute("href")).toBe("/contact");
  expect(anchor("path")?.className).toBe("cta");
  expect(anchor("path")?.getAttribute("aria-label")).toBe("Contact");
  expect(anchor("path")?.getAttribute("target")).toBeNull();
  expect(anchor("path")?.getAttribute("rel")).toBeNull();
  anchor("path")?.click();
  expect(visit).toHaveBeenCalledTimes(1);
  expect(visit.mock.calls[0]?.[0]).toBe("/contact");

  expect(anchor("url")?.getAttribute("href")).toBe("https://example.com/x");
  expect(anchor("url")?.getAttribute("target")).toBeNull();
  expect(anchor("url")?.getAttribute("rel")).toBeNull();
  anchor("url")?.click();
  expect(visit).toHaveBeenCalledTimes(1);
  // `sanitizeUrl` refuses a path that names another host, so neither becomes a link.
  for (const id of ["remote", "backslash"]) {
    expect(anchor(id)).toBeNull();
    expect(document.querySelector(`#${id}`)?.textContent).toBe("Go");
  }

  expect(anchor("field")?.className).toBe("cta");
  expect(anchor("field")?.getAttribute("href")).toBe("/about");
  for (const id of ["tab", "field"]) {
    expect(anchor(id)?.getAttribute("target")).toBe("_blank");
    expect(anchor(id)?.getAttribute("rel")).toBe("noopener noreferrer");
    anchor(id)?.click();
    expect(visit).toHaveBeenCalledTimes(1);
  }

  expect(anchor("none")).toBeNull();
  expect(anchor("empty")).toBeNull();
  expect(document.querySelector("#empty")?.textContent).toBe("Go");
  expect(document.querySelector(".unused")).toBeNull();
  expect(anchor("file")?.getAttribute("download")).toBe(pdfAsset.filename);
  anchor("file")?.click();
  expect(visit).toHaveBeenCalledTimes(1);
  expect(document.querySelector("#none")?.textContent).toBe("Go");
});

test("AC-INERTIA-17 a rich text link is an OxleafLink", async () => {
  const t = await load();
  const visit = vi.spyOn(t.router, "visit").mockImplementation(() => {});
  const doc = {
    type: "doc",
    content: [
      {
        type: "paragraph",
        content: [
          {
            type: "text",
            text: "About",
            marks: [{ type: "link", attrs: { href: "/about", leaf: null, new_tab: false } }],
          },
          {
            type: "text",
            text: "Contact",
            marks: [{ type: "link", attrs: { href: "/contact", leaf: null, new_tab: true } }],
          },
          {
            type: "text",
            text: "Download",
            marks: [
              {
                type: "link",
                attrs: { href: "/file.pdf", leaf: null, asset: pdfAsset, new_tab: false },
              },
            ],
          },
        ],
      },
    ],
  } as RichTextDoc;
  const { RichText } = t;
  function Prose() {
    return <RichText doc={doc} />;
  }
  await start(t, pageProps, Prose);

  const about = document.querySelector<HTMLAnchorElement>('a[href="/about"]');
  expect(about?.getAttribute("target")).toBeNull();
  expect(about?.getAttribute("rel")).toBeNull();
  about?.click();
  const contact = document.querySelector<HTMLAnchorElement>('a[href="/contact"]');
  expect(contact?.getAttribute("target")).toBe("_blank");
  expect(contact?.getAttribute("rel")).toBe("noopener noreferrer");
  contact?.click();
  (document.querySelector('a[href="/file.pdf"]') as HTMLAnchorElement).click();

  expect(visit).toHaveBeenCalledTimes(1);
  expect(visit.mock.calls[0]?.[0]).toBe("/about");
});

test("OxleafLink renders only the children for an href that sanitizeUrl refuses", async () => {
  const t = await load();
  const visit = vi.spyOn(t.router, "visit").mockImplementation(() => {});
  const { OxleafLink } = t;
  const hostile = "javascript:alert(1)";
  const linkMark = (href: string): RichTextTreeNode => ({
    kind: "mark",
    key: "0",
    type: "link",
    attrs: { href, leaf: null, new_tab: false },
    children: [],
  });
  const urlLink = (href: string): LinkValue => ({ type: "url", href, text: null, new_tab: false });
  function Links() {
    return (
      <div>
        <p id="prop">
          <OxleafLink href={hostile} className="unused">
            Prop
          </OxleafLink>
        </p>
        <p id="field">
          <OxleafLink link={urlLink(hostile)}>Field</OxleafLink>
        </p>
        <p id="mark">
          <OxleafLink mark={linkMark(hostile)}>Mark</OxleafLink>
        </p>
        <p id="path">
          <OxleafLink mark={linkMark("/about")}>About</OxleafLink>
        </p>
        <p id="url">
          <OxleafLink link={urlLink(" https://example.com/x\n")}>Example</OxleafLink>
        </p>
      </div>
    );
  }
  await start(t, pageProps, Links);
  const anchor = (id: string) => document.querySelector(`#${id} a`) as HTMLAnchorElement | null;

  const refused = ["prop", "field", "mark"];
  expect(refused.map((id) => anchor(id)?.outerHTML ?? null)).toEqual([null, null, null]);
  expect(refused.map((id) => document.querySelector(`#${id}`)?.textContent)).toEqual([
    "Prop",
    "Field",
    "Mark",
  ]);
  expect(document.querySelector(".unused")).toBeNull();
  expect(document.body.innerHTML).not.toContain("javascript");

  expect(anchor("path")?.getAttribute("href")).toBe("/about");
  anchor("path")?.click();
  expect(visit).toHaveBeenCalledTimes(1);
  expect(visit.mock.calls[0]?.[0]).toBe("/about");
  expect(anchor("url")?.getAttribute("href")).toBe("https://example.com/x");
  anchor("url")?.click();
  expect(visit).toHaveBeenCalledTimes(1);
});

test("AC-INERTIA-24 a visit leaves the preview and drops the merged props", async () => {
  const t = await load();
  await start(t, withPreview(pageProps, PAGE_ID), t.Page, { frame: true });
  send(update(PAGE_ID, 1, pageUpdate("About us and more")));
  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );
  expect(h1()).toBe("About us and more");

  const next = {
    ...pageProps,
    leaf: { ...pageProps.leaf, title: "Our team", path: "/about/team", href: "/about/team" },
  };
  response = pageObject(next, "/about/team");
  t.router.visit("/about/team");
  await vi.waitFor(() => expect(h1()).toBe("Our team"));
  await settle();
  send(update(PAGE_ID, 2, pageUpdate("About us, merged again")));
  await settle();

  expect(h1()).toBe("Our team");
  expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
  expect(html().hasAttribute("data-oxleaf-preview-seq")).toBe(false);
  expect(posted()).not.toContainEqual(rendered(2));
});

test("AC-INERTIA-27 after a visit <html lang> is the locale of the new page's site", async () => {
  const t = await load();
  const { useSite, useStrings } = t;
  function SiteName() {
    const text = useStrings();
    return <p title={text("nav.home")}>{useSite().name}</p>;
  }
  html().setAttribute("lang", "en");
  await start(t, pageProps, SiteName);

  const dutch: LeafProps = {
    ...pageProps,
    site: {
      handle: "demo-nl",
      name: "Nederlands",
      locale: "nl",
      group: "demo",
      url: `${ORIGIN}/nl/`,
    },
  };
  response = pageObject(dutch, "/nl/over-ons");
  t.router.visit("/nl/over-ons");
  await vi.waitFor(() => expect(document.querySelector("p")?.textContent).toBe("Nederlands"));
  expect(document.querySelector("p")?.title).toBe("Start");
  await vi.waitFor(() => expect(html().getAttribute("lang")).toBe("nl"));

  status = 404;
  response = pageObject(notFoundProps, "/missing");
  t.router.visit("/missing");
  await vi.waitFor(() => expect(document.querySelector("p")?.textContent).toBe("English"));
  expect(document.querySelector("p")?.title).toBe("Home");
  await vi.waitFor(() => expect(html().getAttribute("lang")).toBe("en"));
});

test("merged props replace the Inertia page's props on the client, keeping component state", async () => {
  const t = await load();
  const { useLeaf, usePage } = t;
  const seen: string[] = [];
  function Counter() {
    const leaf = useLeaf();
    const [clicks, setClicks] = useState(0);
    seen.push((usePage().props["oxleaf"] as LeafProps).leaf.title);
    return (
      <main>
        <h1>{leaf.leaf.title}</h1>
        <button onClick={() => setClicks((n) => n + 1)}>{String(clicks)}</button>
      </main>
    );
  }
  await start(t, withPreview(pageProps, PAGE_ID), Counter, { frame: true });
  (document.querySelector("button") as HTMLButtonElement).click();
  await vi.waitFor(() => expect(document.querySelector("button")?.textContent).toBe("1"));

  send(update(PAGE_ID, 1, pageUpdate("About us and more")));
  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );

  expect(h1()).toBe("About us and more");
  expect(seen.at(-1)).toBe("About us and more");
  expect(document.querySelector("button")?.textContent).toBe("1");
  expect(http.request).not.toHaveBeenCalled();
});

test("a visit from the not-found page renders the next page with its own props", async () => {
  const t = await load();
  const error = vi.spyOn(console, "error");
  const { useSite } = t;
  function NotFound() {
    return <p>{useSite().name}</p>;
  }
  await start(t, notFoundProps, { NotFound, Page: t.Page }, { component: "NotFound" });
  expect(document.querySelector("p")?.textContent).toBe("English");

  response = pageObject(pageProps, "/about");
  t.router.visit("/about");

  await vi.waitFor(() => expect(h1()).toBe("About us"));
  expect(error).not.toHaveBeenCalled();
});

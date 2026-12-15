// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createApp, defineComponent, h, ref, type App, type Component } from "vue";
import { createInertiaApp, router, usePage, type HttpClient } from "@inertiajs/vue3";
import {
  RichText,
  useLeaf,
  useSite,
  useStrings,
  type LeafProps,
  type LinkValue,
  type NotFoundProps,
  type RichTextTreeNode,
} from "@oxleaf/vue";
import { OxleafLink, oxleafInertia } from "@oxleaf/vue/inertia";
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
import { blocks } from "./fixtures/components.ts";
import { Page } from "./fixtures/page.ts";

const parent = { postMessage: vi.fn() };
let app: App | null = null;
let response: Record<string, unknown> | null = null;
let status = 200;

/** Answers every Inertia request with the page object in `response` and the status in `status`. */
const http: HttpClient = {
  async request() {
    return {
      status,
      data: JSON.stringify(response),
      headers: { "x-inertia": "true", "content-type": "application/json" },
    };
  },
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

async function start(props: LeafProps, page: Component = Page, frame = false): Promise<void> {
  if (frame) Object.defineProperty(window, "parent", { value: parent, configurable: true });
  document.body.innerHTML = '<div id="app"></div>';
  await createInertiaApp({
    page: pageObject(props),
    http,
    resolve: () => page as never,
    setup({ el, App: InertiaApp, props: appProps, plugin }) {
      app = createApp({ render: () => h(InertiaApp, appProps) });
      app.use(plugin).use(oxleafInertia({ blocks })).mount(el);
    },
  });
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
const rendered = (seq: number) => ({ source: "oxleaf", version: 1, type: "preview:rendered", seq });

// An anchor that a test clicks must not make jsdom navigate.
document.addEventListener("click", (event) => event.preventDefault());

beforeEach(() => {
  parent.postMessage.mockClear();
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
});

afterEach(() => {
  app?.unmount();
  app = null;
  response = null;
  status = 200;
  Object.defineProperty(window, "parent", { value: window, configurable: true });
  html().removeAttribute("data-oxleaf-preview");
  html().removeAttribute("data-oxleaf-preview-seq");
  html().removeAttribute("lang");
  vi.restoreAllMocks();
});

test("AC-INERTIA-06 outside preview the page reads its leaf and the bridge stays silent", async () => {
  const post = vi.spyOn(window, "postMessage");
  await start(pageProps);

  expect(document.querySelector("h1")?.textContent).toBe("About us");
  expect(post).not.toHaveBeenCalled();
  expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
});

test("AC-INERTIA-07 in the preview frame an update re-renders the page and is reported", async () => {
  await start(withPreview(pageProps, PAGE_ID), Page, true);
  expect(posted()[0]).toEqual({
    source: "oxleaf",
    version: 1,
    type: "preview:ready",
    leafId: PAGE_ID,
    site: "demo-en",
  });

  send(update(PAGE_ID, 1, pageUpdate("About us and more")));

  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );
  expect(document.querySelector("h1")?.textContent).toBe("About us and more");
  expect(html().getAttribute("data-oxleaf-preview-seq")).toBe("1");
  expect(posted().map((message) => message.type)).toEqual(["preview:ready", "preview:rendered"]);
});

test("AC-INERTIA-08 an update of the menu re-renders the layout, not the page", async () => {
  await start(withPreview(pageProps, MENU_ID), Page, true);

  send(update(MENU_ID, 1, menuUpdate("Start", "Contact")));

  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );
  expect(document.querySelector("nav a")?.textContent).toBe("Start");
  expect(document.querySelector("h1")?.textContent).toBe("About us");
});

test("AC-INERTIA-09 OxleafLink visits paths with Inertia and leaves other links to the browser", async () => {
  const visit = vi.spyOn(router, "visit").mockImplementation(() => {});
  const pageLink = {
    type: "page",
    leaf: pageProps.leaf,
    href: "/about",
    new_tab: true,
    text: null,
  } as const;
  const Links = defineComponent({
    props: { oxleaf: Object, errors: Object },
    setup: () => () =>
      h("div", [
        h("p", { id: "path" }, [
          h(OxleafLink, { href: "/contact", class: "cta", "aria-label": "Contact" }, () => "Go"),
        ]),
        h("p", { id: "url" }, [h(OxleafLink, { href: "https://example.com/x" }, () => "Go")]),
        h("p", { id: "tab" }, [h(OxleafLink, { href: "/contact", newTab: true }, () => "Go")]),
        h("p", { id: "none" }, [h(OxleafLink, { href: null }, () => "Go")]),
        h("p", { id: "empty" }, [h(OxleafLink, { href: "", class: "unused" }, () => "Go")]),
        h("p", { id: "field" }, [
          h(
            OxleafLink,
            { link: pageLink, class: "cta", target: "_self", rel: "opener" },
            () => "Go",
          ),
        ]),
        h("p", { id: "remote" }, [h(OxleafLink, { href: "//other.example/x" }, () => "Go")]),
        h("p", { id: "backslash" }, [h(OxleafLink, { href: "/\\other.example/x" }, () => "Go")]),
        h("p", { id: "file" }, [
          h(
            OxleafLink,
            {
              link: {
                type: "asset",
                href: "/file.pdf",
                text: null,
                asset: pdfAsset,
                new_tab: false,
              },
              download: pdfAsset.filename,
            },
            () => "Download",
          ),
        ]),
      ]),
  });
  await start(pageProps, Links);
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

test("AC-INERTIA-10 a rich text link is an OxleafLink", async () => {
  const visit = vi.spyOn(router, "visit").mockImplementation(() => {});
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
  };
  const Prose = defineComponent({
    props: { oxleaf: Object, errors: Object },
    setup: () => () => h(RichText, { doc: doc as never }),
  });
  await start(pageProps, Prose);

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
  const visit = vi.spyOn(router, "visit").mockImplementation(() => {});
  const hostile = "javascript:alert(1)";
  const linkMark = (href: string): RichTextTreeNode => ({
    kind: "mark",
    key: "0",
    type: "link",
    attrs: { href, leaf: null, new_tab: false },
    children: [],
  });
  const urlLink = (href: string): LinkValue => ({ type: "url", href, text: null, new_tab: false });
  const Links = defineComponent({
    props: { oxleaf: Object, errors: Object },
    setup: () => () =>
      h("div", [
        h("p", { id: "prop" }, [h(OxleafLink, { href: hostile, class: "unused" }, () => "Prop")]),
        h("p", { id: "field" }, [h(OxleafLink, { link: urlLink(hostile) }, () => "Field")]),
        h("p", { id: "mark" }, [h(OxleafLink, { mark: linkMark(hostile) }, () => "Mark")]),
        h("p", { id: "path" }, [h(OxleafLink, { mark: linkMark("/about") }, () => "About")]),
        h("p", { id: "url" }, [
          h(OxleafLink, { link: urlLink(" https://example.com/x\n") }, () => "Example"),
        ]),
      ]),
  });
  await start(pageProps, Links);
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

test("AC-INERTIA-23 a visit leaves the preview and drops the merged props", async () => {
  await start(withPreview(pageProps, PAGE_ID), Page, true);
  send(update(PAGE_ID, 1, pageUpdate("About us and more")));
  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );
  expect(document.querySelector("h1")?.textContent).toBe("About us and more");

  const next = {
    ...pageProps,
    leaf: { ...pageProps.leaf, title: "Our team", path: "/about/team", href: "/about/team" },
  };
  response = pageObject(next, "/about/team");
  router.visit("/about/team");
  await vi.waitFor(() => expect(document.querySelector("h1")?.textContent).toBe("Our team"));
  send(update(PAGE_ID, 2, pageUpdate("About us, merged again")));
  await new Promise((resolve) => setTimeout(resolve, 20));

  expect(document.querySelector("h1")?.textContent).toBe("Our team");
  expect(html().hasAttribute("data-oxleaf-preview")).toBe(false);
  expect(html().hasAttribute("data-oxleaf-preview-seq")).toBe(false);
  expect(posted()).not.toContainEqual(rendered(2));
});

test("AC-INERTIA-26 after a visit <html lang> is the locale of the new page's site", async () => {
  const SiteName = defineComponent({
    props: { oxleaf: Object, errors: Object, oxleafStrings: Object },
    setup() {
      const site = useSite();
      const t = useStrings();
      return () => h("p", { title: t("nav.home") }, site.value.name);
    },
  });
  html().setAttribute("lang", "en");
  await start(pageProps, SiteName);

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
  router.visit("/nl/over-ons");
  await vi.waitFor(() => expect(document.querySelector("p")?.textContent).toBe("Nederlands"));
  expect(document.querySelector("p")?.title).toBe("Start");
  expect(html().getAttribute("lang")).toBe("nl");

  status = 404;
  response = pageObject(notFoundProps, "/missing");
  router.visit("/missing");
  await vi.waitFor(() => expect(document.querySelector("p")?.textContent).toBe("English"));
  expect(document.querySelector("p")?.title).toBe("Home");
  expect(html().getAttribute("lang")).toBe("en");
});

test("merged props replace the Inertia page's props on the client, keeping component state", async () => {
  const Counter = defineComponent({
    props: { oxleaf: Object, errors: Object },
    setup() {
      const leaf = useLeaf();
      const clicks = ref(0);
      return () =>
        h("main", [
          h("h1", leaf.value.leaf.title),
          h("button", { onClick: () => (clicks.value += 1) }, String(clicks.value)),
        ]);
    },
  });
  await start(withPreview(pageProps, PAGE_ID), Counter, true);
  (document.querySelector("button") as HTMLButtonElement).click();
  await vi.waitFor(() => expect(document.querySelector("button")?.textContent).toBe("1"));
  const request = vi.spyOn(http, "request");

  send(update(PAGE_ID, 1, pageUpdate("About us and more")));
  await vi.waitFor(() =>
    expect(parent.postMessage).toHaveBeenLastCalledWith(rendered(1), ADMIN_ORIGIN),
  );

  expect(document.querySelector("h1")?.textContent).toBe("About us and more");
  expect((usePage().props["oxleaf"] as LeafProps).leaf.title).toBe("About us and more");
  expect(document.querySelector("button")?.textContent).toBe("1");
  expect(request).not.toHaveBeenCalled();
});

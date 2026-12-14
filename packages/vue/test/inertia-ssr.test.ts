import { expect, test } from "vitest";
import { createSSRApp, defineComponent, h } from "vue";
import { renderToString } from "vue/server-renderer";
import { createInertiaApp } from "@inertiajs/vue3";
import { oxleafInertia } from "@oxleaf/vue/inertia";
import { useStrings } from "@oxleaf/vue";
import { notFoundProps, pageProps } from "../../core/test/fixtures/props.ts";
import { blocks } from "./fixtures/components.ts";
import { Page } from "./fixtures/page.ts";

test("an Inertia app with oxleafInertia renders on the server from a page object", async () => {
  expect(typeof window).toBe("undefined");
  const page = {
    component: "Page",
    props: { oxleaf: pageProps, errors: {} },
    url: "/about",
    version: "1",
    clearHistory: false,
    encryptHistory: false,
  };

  const { body } = await createInertiaApp({
    page,
    render: renderToString,
    resolve: () => Page as never,
    setup: ({ App, props, plugin }) =>
      createSSRApp({ render: () => h(App, props) })
        .use(plugin)
        .use(oxleafInertia({ blocks })),
  });

  expect(body).toContain("<h1>About us</h1>");
  expect(body).toContain(
    '<nav aria-label="Main menu"><a href="/">Home</a><a href="/contact">Contact</a></nav>',
  );
  expect(body).toContain('data-oxleaf-block="quote"');
});

test("the 404 view renders translated arguments on the server as escaped text", async () => {
  const View = defineComponent({
    inheritAttrs: false,
    setup() {
      const t = useStrings();
      return () => h("p", t("nav.greeting", { name: "<Ada>" }));
    },
  });
  const page = {
    component: "NotFound",
    props: {
      oxleaf: notFoundProps,
      oxleafStrings: {
        "nav.greeting": { locale: "en", parts: [{ text: "Hello " }, { argument: "name" }] },
      },
      errors: {},
    },
    url: "/missing",
    version: "1",
    clearHistory: false,
    encryptHistory: false,
  };
  const { body } = await createInertiaApp({
    page,
    render: renderToString,
    resolve: () => View as never,
    setup: ({ App, props, plugin }) =>
      createSSRApp({ render: () => h(App, props) })
        .use(plugin)
        .use(oxleafInertia()),
  });
  expect(body).toContain("<p>Hello &lt;Ada&gt;</p>");
});

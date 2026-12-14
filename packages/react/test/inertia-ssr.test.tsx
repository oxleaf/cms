import { expect, test } from "vitest";
import { renderToString } from "react-dom/server";
import { createInertiaApp } from "@inertiajs/react";
import { OxleafInertia } from "@oxleaf/react/inertia";
import { useStrings } from "@oxleaf/react";
import { notFoundProps, pageProps } from "../../core/test/fixtures/props.ts";
import { blocks } from "./fixtures/components.tsx";
import { Page } from "./fixtures/page.tsx";

test("AC-INERTIA-25 an Inertia app with OxleafInertia renders on the server from a page object", async () => {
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
    setup: ({ App, props }) => (
      <OxleafInertia initialPage={props.initialPage} blocks={blocks}>
        <App {...props} />
      </OxleafInertia>
    ),
  } as never);

  expect(body).toContain("<h1>About us</h1>");
  expect(body).toContain(
    '<nav aria-label="Main menu"><a href="/">Home</a><a href="/contact">Contact</a></nav>',
  );
  expect(body).toContain('data-oxleaf-block="quote"');
});

test("the 404 view renders translated arguments on the server as escaped text", async () => {
  function View() {
    const t = useStrings();
    return <p>{t("nav.greeting", { name: "<Ada>" })}</p>;
  }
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
    setup: ({ App, props }) => (
      <OxleafInertia initialPage={props.initialPage}>
        <App {...props} />
      </OxleafInertia>
    ),
  } as never);
  expect(body).toContain("<p>Hello &lt;Ada&gt;</p>");
});

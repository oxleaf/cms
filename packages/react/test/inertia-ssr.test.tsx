import { expect, test } from "vitest";
import { renderToString } from "react-dom/server";
import { createInertiaApp } from "@inertiajs/react";
import { OxleafInertia } from "@oxleaf/react/inertia";
import { pageProps } from "../../core/test/fixtures/props.ts";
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

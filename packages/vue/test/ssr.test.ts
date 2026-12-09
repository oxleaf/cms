import { expect, test } from "vitest";
import { renderToString } from "vue/server-renderer";
import { ssrApp } from "./fixtures/ssr-app.ts";
import { QUOTE_1 } from "../../core/test/fixtures/props.ts";

test("AC-VUE-09 the components render on the server without DOM globals", async () => {
  expect(typeof window).toBe("undefined");
  expect(typeof document).toBe("undefined");

  const html = await renderToString(ssrApp());

  expect(html).toContain(`<blockquote data-oxleaf-uid="${QUOTE_1}" data-oxleaf-block="quote">`);
  expect(html).toContain("<p>Welcome to Oxleaf.</p>");
});

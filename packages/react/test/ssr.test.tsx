import { expect, test } from "vitest";
import { renderToString } from "react-dom/server";
import { ssrTree } from "./fixtures/ssr-tree.tsx";
import { QUOTE_1 } from "../../core/test/fixtures/props.ts";

test("AC-REACT-09 the components render on the server without DOM globals", () => {
  expect(typeof window).toBe("undefined");
  expect(typeof document).toBe("undefined");

  const html = renderToString(ssrTree());

  expect(html).toContain(`<blockquote data-oxleaf-uid="${QUOTE_1}" data-oxleaf-block="quote">`);
  expect(html).toContain("<p>Welcome to Oxleaf.</p>");
});

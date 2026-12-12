// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { renderToString } from "react-dom/server";
import { clientApp, ssrHtml } from "../../vue/test/fixtures/ssr-app.ts";
import { ssrTree } from "./fixtures/ssr-tree.tsx";
import { cleanup, render } from "./fixtures/render.tsx";

afterEach(cleanup);

/**
 * A copy of what `node` holds, without its comment nodes and its empty text nodes: the anchors a
 * renderer keeps around a fragment, which render nothing. The container's own attributes are left
 * out (Vue marks the element it mounts on with `data-v-app`).
 */
function markup(node: Node): Node {
  const copy = document.createElement("div");
  for (const child of node.childNodes) copy.append(child.cloneNode(true));
  const walker = document.createTreeWalker(copy, NodeFilter.SHOW_COMMENT | NodeFilter.SHOW_TEXT);
  const anchors: Node[] = [];
  while (walker.nextNode()) {
    const current = walker.currentNode;
    if (current.nodeType === Node.COMMENT_NODE || current.textContent === "") anchors.push(current);
  }
  for (const anchor of anchors) anchor.parentNode?.removeChild(anchor);
  return copy;
}

function container(html: string): HTMLElement {
  const element = document.createElement("div");
  element.innerHTML = html;
  return element;
}

test("AC-REACT-15 the React components render the DOM of their Vue counterparts", async () => {
  const vue = document.createElement("div");
  document.body.append(vue);
  const app = clientApp();
  app.mount(vue);
  const react = render(ssrTree()).container;

  try {
    expect(react.querySelectorAll("[data-oxleaf-block]")).toHaveLength(3);
    expect(vue.querySelectorAll("[data-oxleaf-block]")).toHaveLength(3);
    const same = markup(vue).isEqualNode(markup(react));
    expect(same, `${vue.innerHTML}\n!=\n${react.innerHTML}`).toBe(true);
  } finally {
    app.unmount();
  }

  // The server renders agree as well: Vue marks fragments with comments, React separates text.
  const vueHtml = container(await ssrHtml());
  const reactHtml = container(renderToString(ssrTree()));
  const sameOnServer = markup(vueHtml).isEqualNode(markup(reactHtml));
  expect(sameOnServer, `${vueHtml.innerHTML}\n!=\n${reactHtml.innerHTML}`).toBe(true);
});

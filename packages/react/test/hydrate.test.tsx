// @vitest-environment jsdom
import { expect, test, vi } from "vitest";
import { act } from "react";
import { hydrateRoot, type Root } from "react-dom/client";
import { renderToString } from "react-dom/server";
import { ssrTree } from "./fixtures/ssr-tree.tsx";

test("AC-REACT-10 the server's HTML hydrates without a mismatch", () => {
  const html = renderToString(ssrTree());
  const container = document.createElement("div");
  container.innerHTML = html;
  document.body.append(container);
  const before = container.innerHTML;
  expect(before).toContain("<h1>About us</h1>");
  const error = vi.spyOn(console, "error");

  let root: Root | null = null;
  act(() => {
    root = hydrateRoot(container, ssrTree());
  });

  expect(error).not.toHaveBeenCalled();
  expect(container.innerHTML).toBe(before);
  act(() => root?.unmount());
});

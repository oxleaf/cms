// Rendering into a jsdom container with `react-dom/client`, inside `act`.

import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";

const mounted: { root: Root; container: HTMLElement }[] = [];

/** Renders `node` into a new container attached to the document; returns it and its root. */
export function render(node: ReactNode): { container: HTMLElement; root: Root } {
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  act(() => root.render(node));
  mounted.push({ root, container });
  return { container, root };
}

/** Renders `node` again into the root of an earlier `render`. */
export function rerender(root: Root, node: ReactNode): void {
  act(() => root.render(node));
}

/** Unmounts every tree rendered so far and empties the document. */
export function cleanup(): void {
  for (const { root } of mounted.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
}

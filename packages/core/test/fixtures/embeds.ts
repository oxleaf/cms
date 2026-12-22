// What the player tests of the Vue and React packages share.

import type { EmbedValue } from "@oxleaf/core";
import { imageAsset } from "./props.ts";
import { embedCases } from "./vectors.ts";

/** A YouTube video with a poster. */
export const video: EmbedValue = { ...(embedCases[0]!.embed as EmbedValue), poster: imageAsset };

/** Another video, at Vimeo. */
export const otherVideo = embedCases.find((vector) => vector.name === "vimeo")!.embed as EmbedValue;

/** `node` with every inline style written the way the DOM writes it. */
export function withStyles<T extends Element>(node: T): T {
  for (const element of node.querySelectorAll<HTMLElement>("[style]")) {
    element.style.cssText = element.getAttribute("style") ?? "";
  }
  return node;
}

/** A container with the HTML of a vector's player. */
export function playerDom(html: string): HTMLElement {
  const container = document.createElement("div");
  container.innerHTML = html;
  return withStyles(container);
}

/** Every URL in `html` that a browser would load or follow at a video provider. */
export function providerUrls(html: string): string[] {
  return html.match(/https?:\/\/[^"'\s]*(youtube|youtu\.be|ytimg|vimeo)[^"'\s]*/g) ?? [];
}

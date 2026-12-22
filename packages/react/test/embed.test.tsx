// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import { act } from "react";
import { hydrateRoot, type Root } from "react-dom/client";
import { renderToString } from "react-dom/server";
import { OxleafEmbed, OxleafProvider, type EmbedValue } from "@oxleaf/react";
import {
  otherVideo,
  playerDom,
  providerUrls,
  video,
  withStyles,
} from "../../core/test/fixtures/embeds.ts";
import { imageAsset, pageProps } from "../../core/test/fixtures/props.ts";
import { embedCases } from "../../core/test/fixtures/vectors.ts";
import { cleanup, render, rerender } from "./fixtures/render.tsx";

afterEach(cleanup);

async function play(container: HTMLElement) {
  await act(async () => container.querySelector("button")?.click());
}

test("AC-REACT-16 pressing play renders the player of every vector", async () => {
  for (const { name, embed, player } of embedCases) {
    const { container } = render(<OxleafEmbed embed={embed as EmbedValue | null} />);
    if (player === null) {
      expect(container.childNodes, name).toHaveLength(0);
      continue;
    }
    expect(container.querySelector("iframe"), name).toBeNull();
    expect(container.querySelector("button")?.textContent, name).toBe(player.title);

    await play(container);

    const actual = withStyles(container).firstElementChild as Element;
    const expected = playerDom(player.html).firstElementChild as Element;
    expect(actual.isEqualNode(expected), `${name}: ${actual.outerHTML}`).toBe(true);
    expect(document.activeElement, name).toBe(container.querySelector("iframe"));
  }
});

test("AC-REACT-17 the poster contacts no provider and the title names the button", () => {
  const { container } = render(
    <OxleafEmbed embed={video} transform="card" sizes="50vw" className="wide" />,
  );

  const wrapper = container.firstElementChild as HTMLElement;
  const button = wrapper.firstElementChild as HTMLButtonElement;
  const img = button.querySelector("picture img") as HTMLImageElement;
  expect(wrapper.className).toBe("wide");
  expect(button.getAttribute("type")).toBe("button");
  expect(img.getAttribute("src")).toBe(imageAsset.transforms["card"]!.src);
  expect(img.getAttribute("sizes")).toBe("50vw");
  expect(img.getAttribute("alt")).toBe("");
  expect(button.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(button.textContent).toBe("Launch");
  expect(providerUrls(container.innerHTML)).toEqual([]);
});

test("AC-REACT-18 consent decides, and the prop goes before the provider", async () => {
  const site = vi.fn(() => false);
  const refused = render(
    <OxleafProvider value={pageProps} embedConsent={site}>
      <OxleafEmbed embed={video} />
    </OxleafProvider>,
  ).container;
  await play(refused);
  expect(site).toHaveBeenCalledExactlyOnceWith(video);
  expect(refused.querySelector("iframe")).toBeNull();

  let answer: (allowed: boolean) => void = () => {};
  const own = vi.fn(() => new Promise<boolean>((resolve) => (answer = resolve)));
  const asked = render(
    <OxleafProvider value={pageProps} embedConsent={site}>
      <OxleafEmbed embed={video} consent={own} />
    </OxleafProvider>,
  ).container;
  await play(asked);
  await play(asked);
  expect(own).toHaveBeenCalledTimes(1);
  expect(site).toHaveBeenCalledTimes(1);
  expect(asked.querySelector("iframe")).toBeNull();
  await act(async () => answer(true));
  expect(asked.querySelector("iframe")).not.toBeNull();
});

test("AC-REACT-19 another video in the same place starts with its poster", async () => {
  const { container, root } = render(<OxleafEmbed embed={video} />);
  await play(container);
  expect(container.querySelector("iframe")).not.toBeNull();

  rerender(root, <OxleafEmbed embed={otherVideo} />);

  expect(container.querySelector("iframe")).toBeNull();
  expect(container.querySelector("button")?.textContent).toBe("Teaser");

  // An answer to the question about the first video does not load the second.
  let answer: (allowed: boolean) => void = () => {};
  const consent = () => new Promise<boolean>((resolve) => (answer = resolve));
  rerender(root, <OxleafEmbed embed={video} consent={consent} />);
  await play(container);
  rerender(root, <OxleafEmbed embed={otherVideo} consent={consent} />);
  await act(async () => answer(true));
  expect(container.querySelector("iframe")).toBeNull();
});

test("AC-REACT-20 the server renders the poster, and it hydrates without a mismatch", () => {
  const html = renderToString(<OxleafEmbed embed={video} />);
  expect(html).toContain("aspect-ratio:16/9");
  expect(html).not.toContain("<iframe");
  expect(providerUrls(html)).toEqual([]);

  const container = document.createElement("div");
  container.innerHTML = html;
  const before = container.innerHTML;
  const error = vi.spyOn(console, "error");
  let root: Root | null = null;
  act(() => {
    root = hydrateRoot(container, <OxleafEmbed embed={video} />);
  });
  expect(error).not.toHaveBeenCalled();
  expect(container.innerHTML).toBe(before);
  act(() => root?.unmount());
});

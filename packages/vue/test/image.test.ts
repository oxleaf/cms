// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { createApp, h, type App } from "vue";
import { OxleafImage } from "@oxleaf/vue";
import { imageAsset } from "../../core/test/fixtures/props.ts";

const apps: App[] = [];

function mount(props: Record<string, unknown>): HTMLElement {
  const container = document.createElement("div");
  const app = createApp({ render: () => h(OxleafImage, props) });
  apps.push(app);
  app.mount(container);
  return container;
}

afterEach(() => {
  for (const app of apps.splice(0)) app.unmount();
});

function attributes(element: Element): Record<string, string> {
  return Object.fromEntries(
    [...element.attributes].map((attribute) => [attribute.name, attribute.value]),
  );
}

test("AC-VUE-13 OxleafImage renders the image markup of a transform, the original, or nothing", () => {
  const card = imageAsset.transforms["card"]!;
  const fallback = card.sources[card.sources.length - 1]!;

  const transformed = mount({
    asset: imageAsset,
    transform: "card",
    sizes: "100vw",
    class: "hero",
  });
  const picture = transformed.firstElementChild as HTMLElement;
  expect(transformed.children).toHaveLength(1);
  expect(picture.tagName).toBe(card.sources.length > 1 ? "PICTURE" : "IMG");
  const sources = [...picture.querySelectorAll("source")];
  expect(sources.map(attributes)).toEqual(
    card.sources
      .slice(0, -1)
      .map((source) => ({ type: source.type, srcset: source.srcset, sizes: "100vw" })),
  );
  const img = picture.querySelector("img") as HTMLImageElement;
  expect(attributes(img)).toEqual({
    src: card.src,
    srcset: fallback.srcset,
    sizes: "100vw",
    width: "600",
    height: "400",
    alt: imageAsset.alt,
    class: "hero",
    loading: "lazy",
  });

  const original = mount({ asset: imageAsset });
  expect(original.children).toHaveLength(1);
  expect(original.firstElementChild?.tagName).toBe("IMG");
  expect(attributes(original.firstElementChild as Element)).toEqual({
    src: imageAsset.url,
    width: "2400",
    height: "1600",
    alt: imageAsset.alt,
    loading: "lazy",
  });

  const none = mount({ asset: null });
  expect(none.children).toHaveLength(0);
});

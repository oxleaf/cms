// The app of the server-rendering checks: blocks, rich text and an image over the fixture props.

import { createApp, createSSRApp, defineComponent, h } from "vue";
import { renderToString } from "vue/server-renderer";
import { OxleafBlocks, OxleafImage, createOxleaf, useLeaf, type Block } from "@oxleaf/vue";
import { imageAsset, pageProps } from "../../../core/test/fixtures/props.ts";
import { blocks } from "./components.ts";

const SsrPage = defineComponent({
  setup() {
    const leaf = useLeaf();
    return () =>
      h("main", [
        h("h1", leaf.value.leaf.title),
        h(OxleafBlocks, { blocks: leaf.value.fields["blocks"] as Block[] }),
        h(OxleafImage, { asset: imageAsset, transform: "card", sizes: "100vw", class: "hero" }),
      ]);
  },
});

export function ssrApp() {
  return createSSRApp(SsrPage).use(createOxleaf({ props: () => pageProps, blocks }));
}

/** The same app for a client-side render, without hydration. */
export function clientApp() {
  return createApp(SsrPage).use(createOxleaf({ props: () => pageProps, blocks }));
}

/** The HTML of the server render of `ssrApp`. */
export function ssrHtml(): Promise<string> {
  return renderToString(ssrApp());
}

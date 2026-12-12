// The tree of the server-rendering checks: blocks, rich text and an image over the fixture props.

import { OxleafBlocks, OxleafImage, OxleafProvider, useLeaf, type Block } from "@oxleaf/react";
import { imageAsset, pageProps } from "../../../core/test/fixtures/props.ts";
import { blocks } from "./components.tsx";

function SsrPage() {
  const leaf = useLeaf();
  return (
    <main>
      <h1>{leaf.leaf.title}</h1>
      <OxleafBlocks blocks={leaf.fields["blocks"] as Block[]} />
      <OxleafImage asset={imageAsset} transform="card" sizes="100vw" className="hero" />
    </main>
  );
}

export function ssrTree() {
  return (
    <OxleafProvider value={pageProps} blocks={blocks}>
      <SsrPage />
    </OxleafProvider>
  );
}

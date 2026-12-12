import { OxleafImage } from "@oxleaf/react";

import type { BlockProps, HeroBlock } from "../types";

export default function Hero({ block, attrs }: BlockProps<HeroBlock>) {
  return (
    <section {...attrs}>
      <OxleafImage asset={block.image} transform="wide" sizes="100vw" loading="eager" />
      <p>{block.heading}</p>
      {block.subheading ? <p>{block.subheading}</p> : null}
    </section>
  );
}

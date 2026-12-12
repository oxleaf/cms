import { OxleafImage } from "@oxleaf/react";

import type { BlockProps, ImageBlock } from "../types";

export default function Image({ block, attrs }: BlockProps<ImageBlock>) {
  return (
    <figure {...attrs}>
      <OxleafImage asset={block.image} transform="card" sizes="100vw" />
      {block.caption ? <figcaption>{block.caption}</figcaption> : null}
    </figure>
  );
}

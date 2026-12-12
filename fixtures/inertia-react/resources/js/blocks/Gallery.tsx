import { OxleafImage } from "@oxleaf/react";

import type { BlockProps, GalleryBlock } from "../types";

export default function Gallery({ block, attrs }: BlockProps<GalleryBlock>) {
  return (
    <div {...attrs}>
      {(block.images ?? []).map((image) => (
        <OxleafImage key={image.id} asset={image} transform="square" sizes="33vw" />
      ))}
    </div>
  );
}

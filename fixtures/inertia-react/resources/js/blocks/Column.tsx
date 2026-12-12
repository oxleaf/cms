import { OxleafBlocks } from "@oxleaf/react";

import type { BlockProps, ColumnBlock } from "../types";

export default function Column({ block, attrs }: BlockProps<ColumnBlock>) {
  return (
    <div {...attrs}>
      <OxleafBlocks blocks={block.content} />
    </div>
  );
}

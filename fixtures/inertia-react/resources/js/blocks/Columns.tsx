import { OxleafBlocks } from "@oxleaf/react";

import type { BlockProps, ColumnsBlock } from "../types";

export default function Columns({ block, attrs }: BlockProps<ColumnsBlock>) {
  return (
    <div {...attrs}>
      <OxleafBlocks blocks={block.columns} />
    </div>
  );
}

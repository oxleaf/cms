import { RichText } from "@oxleaf/react";

import type { BlockProps, TextBlock } from "../types";

export default function Text({ block, attrs }: BlockProps<TextBlock>) {
  return (
    <div {...attrs}>
      <RichText doc={block.body} />
    </div>
  );
}

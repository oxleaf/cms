import { OxleafBlocks, type BlockComponentProps } from "@oxleaf/react";

export default function Columns({ block, attrs }: BlockComponentProps<"columns">) {
  return (
    <div {...attrs} className="grid gap-8 md:grid-flow-col md:auto-cols-fr">
      <OxleafBlocks blocks={block.columns} />
    </div>
  );
}

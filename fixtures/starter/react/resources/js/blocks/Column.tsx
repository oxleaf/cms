import { OxleafBlocks, type BlockComponentProps } from "@oxleaf/react";

export default function Column({ block, attrs }: BlockComponentProps<"column">) {
  return (
    <div {...attrs} className="flex flex-col gap-4">
      <OxleafBlocks blocks={block.content} />
    </div>
  );
}

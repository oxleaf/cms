import { RichText, type BlockComponentProps } from "@oxleaf/react";

export default function Text({ block, attrs }: BlockComponentProps<"text">) {
  return (
    <div {...attrs}>
      <RichText doc={block.body} className="rich-text" />
    </div>
  );
}

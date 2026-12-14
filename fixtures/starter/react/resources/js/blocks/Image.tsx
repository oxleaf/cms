import { OxleafImage, type BlockComponentProps } from "@oxleaf/react";

export default function Image({ block, attrs }: BlockComponentProps<"image">) {
  return (
    <figure {...attrs}>
      <OxleafImage
        asset={block.image}
        transform="card"
        sizes="(min-width: 56rem) 28rem, 100vw"
        className="w-full rounded"
      />
      {block.caption && (
        <figcaption className="mt-2 text-sm text-ink/70">{block.caption}</figcaption>
      )}
    </figure>
  );
}

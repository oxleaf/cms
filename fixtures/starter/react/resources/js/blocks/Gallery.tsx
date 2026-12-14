import { OxleafImage, type BlockComponentProps } from "@oxleaf/react";

export default function Gallery({ block, attrs }: BlockComponentProps<"gallery">) {
  return (
    <div {...attrs} className="grid grid-cols-2 gap-4 md:grid-cols-3">
      {block.images.map((image) => (
        <OxleafImage
          key={image.id}
          asset={image}
          transform="card"
          sizes="(min-width: 48rem) 33vw, 50vw"
          className="w-full rounded"
        />
      ))}
    </div>
  );
}

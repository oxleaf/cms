import { OxleafImage, type BlockComponentProps } from "@oxleaf/react";

export default function Hero({ block, attrs }: BlockComponentProps<"hero">) {
  return (
    <section {...attrs} className="relative overflow-hidden rounded-lg bg-ink text-paper">
      <OxleafImage
        asset={block.image}
        transform="wide"
        sizes="(min-width: 56rem) 56rem, 100vw"
        loading="eager"
        className="absolute inset-0 h-full w-full object-cover opacity-40"
      />
      <div className="relative px-8 py-16">
        <p className="text-3xl font-semibold">{block.heading}</p>
        {block.subheading && <p className="mt-2 text-lg">{block.subheading}</p>}
      </div>
    </section>
  );
}

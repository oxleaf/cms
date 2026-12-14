import type { BlockComponentProps } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

export default function Cta({ block, attrs }: BlockComponentProps<"cta">) {
  return (
    <div {...attrs}>
      <OxleafLink
        link={block.link}
        className="inline-block rounded bg-rust px-5 py-3 font-semibold text-paper"
      >
        {block.label}
      </OxleafLink>
    </div>
  );
}

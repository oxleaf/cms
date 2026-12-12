import { OxleafLink } from "@oxleaf/react/inertia";

import type { BlockProps, CtaBlock } from "../types";

export default function Cta({ block, attrs }: BlockProps<CtaBlock>) {
  return (
    <div {...attrs}>
      <OxleafLink link={block.link}>{block.label}</OxleafLink>
    </div>
  );
}

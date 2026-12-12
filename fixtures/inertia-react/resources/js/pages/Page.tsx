import { OxleafBlocks, useLeaf } from "@oxleaf/react";

import SiteLayout from "../components/SiteLayout";
import type { PageFields } from "../types";

export default function Page() {
  const page = useLeaf();
  const fields = page.fields as unknown as PageFields;
  return (
    <SiteLayout>
      <h1>{page.leaf.title}</h1>
      <OxleafBlocks blocks={fields.blocks} />
    </SiteLayout>
  );
}

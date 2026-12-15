import { OxleafBlocks, useLeaf } from "@oxleaf/react";

import SiteLayout from "../components/SiteLayout";

export default function Page() {
  const { leaf, fields, alternates } = useLeaf<"page">();

  return (
    <SiteLayout alternates={alternates}>
      <h1 className="mb-8 text-4xl font-semibold">{leaf.title}</h1>
      <div className="flex flex-col gap-8">
        <OxleafBlocks blocks={fields.blocks} />
      </div>
    </SiteLayout>
  );
}

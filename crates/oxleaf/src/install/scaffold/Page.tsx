import { OxleafBlocks, useLeaf } from "@oxleaf/react";

export default function Page() {
  const page = useLeaf<"page">();

  return (
    <main>
      <h1>{page.fields.title}</h1>
      <OxleafBlocks blocks={page.fields.blocks} />
    </main>
  );
}

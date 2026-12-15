import type { LeafRef } from "@oxleaf/core";
import { OxleafBlocks, useLeaf } from "@oxleaf/react";

import ArticleCard from "../components/ArticleCard";
import SiteLayout from "../components/SiteLayout";

export default function Page() {
  const { leaf, fields, data, alternates } = useLeaf<"page">();
  const articles = (data["articles"] ?? []) as LeafRef<"article">[];

  return (
    <SiteLayout alternates={alternates}>
      <h1 className="mb-8 text-4xl font-semibold">{leaf.title}</h1>
      <div className="flex flex-col gap-8">
        <OxleafBlocks blocks={fields.blocks} />
      </div>
      {articles.length > 0 && (
        <ul className="mt-8 divide-y divide-ink/10">
          {articles.map((article) => (
            <li key={article.id}>
              <ArticleCard article={article} />
            </li>
          ))}
        </ul>
      )}
    </SiteLayout>
  );
}

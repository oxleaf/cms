import type { LeafRef } from "@oxleaf/core";
import { useLeaf, useStrings } from "@oxleaf/react";

import ArticleCard from "../components/ArticleCard";
import SiteLayout from "../components/SiteLayout";

export default function Category() {
  const { leaf, fields, data, alternates } = useLeaf<"category">();
  const articles = (data["articles"] ?? []) as LeafRef<"article">[];
  const t = useStrings();

  return (
    <SiteLayout alternates={alternates}>
      <h1 className="mb-4 text-4xl font-semibold">{leaf.title}</h1>
      {fields.description && <p className="mb-8 text-lg">{fields.description}</p>}
      {articles.length > 0 ? (
        <ul className="divide-y divide-ink/10">
          {articles.map((article) => (
            <li key={article.id}>
              <ArticleCard article={article} />
            </li>
          ))}
        </ul>
      ) : (
        <p>{t("category.empty")}</p>
      )}
    </SiteLayout>
  );
}

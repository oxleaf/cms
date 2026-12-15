import type { LeafRef } from "@oxleaf/core";
import { OxleafImage, useSite } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

import { formatDate } from "../date";

export default function ArticleCard({ article }: { article: LeafRef<"article"> }) {
  const site = useSite();
  const published = formatDate(article.fields?.published_at ?? null, site.locale);

  return (
    <OxleafLink href={article.href} className="flex gap-4 py-4">
      <OxleafImage
        asset={article.fields?.hero_image}
        transform="card"
        sizes="12rem"
        className="h-24 w-36 rounded object-cover"
      />
      <span className="flex flex-col">
        <span className="text-lg font-semibold">{article.title}</span>
        {published && (
          <time
            dateTime={article.fields?.published_at ?? undefined}
            className="text-sm text-ink/70"
          >
            {published}
          </time>
        )}
      </span>
    </OxleafLink>
  );
}

import { RichText, useLeaf } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

import SiteLayout from "../components/SiteLayout";
import type { ArticleFields } from "../types";

export default function Article() {
  const article = useLeaf();
  const fields = article.fields as unknown as ArticleFields;
  return (
    <SiteLayout>
      <article>
        <h1>{article.leaf.title}</h1>
        {fields.category ? (
          <p>
            <OxleafLink href={fields.category.href}>{fields.category.title}</OxleafLink>
          </p>
        ) : null}
        <p data-oxleaf-field="summary">{fields.summary}</p>
        <RichText doc={fields.body} field="body" />
      </article>
    </SiteLayout>
  );
}

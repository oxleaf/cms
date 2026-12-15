import { OxleafImage, RichText, useLeaf, useStrings } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

import SiteLayout from "../components/SiteLayout";
import { formatDate } from "../date";

export default function Article() {
  const { leaf, fields, site, alternates } = useLeaf<"article">();
  const t = useStrings();
  const published = formatDate(fields.published_at, site.locale);

  return (
    <SiteLayout alternates={alternates}>
      <article className="flex flex-col gap-6">
        <h1 className="text-4xl font-semibold">{leaf.title}</h1>
        <p className="text-sm text-ink/70">
          {published && (
            <>
              {t("article.published")}{" "}
              <time dateTime={fields.published_at ?? undefined}>{published}</time>
            </>
          )}
          {fields.category && (
            <>
              {published && " · "}
              <OxleafLink href={fields.category.href} className="underline">
                {fields.category.title}
              </OxleafLink>
            </>
          )}
        </p>
        <OxleafImage
          asset={fields.hero_image}
          transform="wide"
          sizes="(min-width: 56rem) 56rem, 100vw"
          loading="eager"
          className="w-full rounded"
        />
        <p data-oxleaf-field="summary" className="text-xl">
          {fields.summary}
        </p>
        <RichText doc={fields.body} field="body" className="rich-text" />
      </article>
    </SiteLayout>
  );
}

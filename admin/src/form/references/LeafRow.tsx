import type { ReactNode } from "react";
import { contentTypeOf, siteOf, type SchemaDescription } from "../../data/schema";
import { pickLabel, t, useLanguage } from "../../i18n";
import { StatusBadge, type Status } from "../../ui/StatusBadge";
import type { LeafSummary } from "../refs";

const STATUSES: readonly string[] = ["draft", "published", "changed", "scheduled", "disabled"];

/** The status of a leaf summary or of a picker's row, when it names one. */
export function statusOf(summary: { readonly status?: unknown } | null | undefined): Status | null {
  const status = summary?.status;
  return typeof status === "string" && STATUSES.includes(status) ? (status as Status) : null;
}

/**
 * A referenced leaf as a row: its title, content type, path and status, with the warning "Not
 * enabled on {site}" when it is disabled on the form's site; "Missing item" for a leaf that no
 * longer exists (`null`). `children` are the row's controls.
 */
export function LeafRow({
  id,
  summary,
  schema,
  site,
  showType = true,
  children,
}: {
  id: string;
  summary: LeafSummary | null | undefined;
  schema: SchemaDescription;
  site: string;
  showType?: boolean;
  children?: ReactNode;
}) {
  const language = useLanguage();
  const status = statusOf(summary);
  const type = showType ? contentTypeOf(schema, summary?.content_type) : null;
  const siteName = siteOf(schema, site)?.site.name ?? site;
  let body: ReactNode;
  if (summary === null) {
    body = <span className="text-base text-text">{t("relation.missing")}</span>;
  } else {
    const title =
      typeof summary?.title === "string"
        ? summary.title === ""
          ? t("common.untitled")
          : summary.title
        : id;
    const meta = [type === null ? null : pickLabel(type.label, language), summary?.path ?? null]
      .filter((part): part is string => typeof part === "string" && part !== "")
      .join(" · ");
    body = (
      <>
        <span data-row-title="" className="text-base text-text">
          {title}
        </span>
        {meta === "" ? null : <span className="text-sm text-muted">{meta}</span>}
        {status === "disabled" ? (
          <span className="text-sm text-warning">
            {t("relation.notEnabled", { site: siteName })}
          </span>
        ) : null}
      </>
    );
  }
  return (
    <div className="flex min-w-0 flex-1 items-center gap-3 max-md:flex-wrap max-md:gap-y-1">
      <div className="flex min-w-0 flex-1 flex-col max-md:basis-40">{body}</div>
      {status === null || summary === null ? null : <StatusBadge status={status} />}
      {children}
    </div>
  );
}

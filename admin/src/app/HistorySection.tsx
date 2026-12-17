import { clsx } from "clsx";
import { useId } from "react";
import { useSchema } from "../data/schema";
import { t } from "../i18n";
import { formatDateTime } from "../i18n/format";
import { actorName } from "../state/conflict";
import { Link } from "../ui/Link";
import { DetailsSection } from "./DetailsSection";
import { revisionEvent, type RevisionRow } from "./revisionEvent";

/**
 * The section "History ({n})" of the Details aside: the newest revisions as a timeline (what
 * happened, by whom and when; the newest with a filled dot) and "View all" to the revisions screen.
 */
export function HistorySection({
  count,
  revisions,
  href,
  className,
}: {
  /** The number of revisions of the leaf on this site. */
  count: number;
  /** The newest revisions, the newest first. */
  revisions: readonly RevisionRow[];
  /** The revisions screen. */
  href: string;
  className?: string;
}) {
  const schema = useSchema();
  const headingId = useId();
  return (
    <DetailsSection
      title={t("leaf.historyCount", { n: count })}
      headingId={headingId}
      data-section="history"
      className={className}
      action={
        <Link
          to={href}
          aria-describedby={headingId}
          className="inline-flex min-h-6 items-center text-base font-medium"
        >
          {t("details.viewAll")}
        </Link>
      }
    >
      {schema === null || revisions.length === 0 ? null : (
        <ol aria-labelledby={headingId} className="flex flex-col gap-3.5">
          {revisions.map((revision, index) => (
            <li key={revision.id} className="flex items-start gap-3">
              <span
                aria-hidden="true"
                className={clsx(
                  "mt-1.5 size-[7px] shrink-0 rounded-full border",
                  index === 0 ? "border-text bg-text" : "border-muted",
                )}
              />
              <span className="flex min-w-0 flex-col gap-px">
                <span className="text-base font-medium text-text">
                  {revisionEvent(revision, schema)}
                </span>
                <span className="text-sm text-muted">
                  {t("details.revisionBy", {
                    actor: actorName(revision.actor),
                    date: formatDateTime(revision.at),
                  })}
                </span>
              </span>
            </li>
          ))}
        </ol>
      )}
    </DetailsSection>
  );
}

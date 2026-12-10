import { useMemo } from "react";
import { useCurrentSite } from "../app/currentSite";
import { ScreenHeading } from "../app/ScreenHeading";
import type { ViewProps } from "../app/views";
import { siteOf, useSchema } from "../data/schema";
import { createLeafForm } from "../form/model";
import { t } from "../i18n";
import { Link } from "../ui/Link";
import { StatusBadge, type Status } from "../ui/StatusBadge";

/** The part of `leaf_get` the screen's frame reads. */
interface LeafDoc {
  leaf: string;
  title: string;
  status: Status;
  localizations: readonly { site: string; state: "absent" | "enabled" | "disabled" }[];
}

/**
 * The view `leaf.edit`: the one leaf form of the edit screen, under its action bar with the
 * title, the status and the site. On a site where the leaf is not enabled it shows that instead.
 */
export default function View({ props }: ViewProps) {
  const form = useMemo(() => createLeafForm(props["leaf"]), [props]);
  const schema = useSchema();
  const place = useCurrentSite();
  const leaf = (props["leaf"] ?? {}) as Partial<LeafDoc>;
  const title = leaf.title === undefined || leaf.title === "" ? t("common.untitled") : leaf.title;
  const status: Status = leaf.status ?? "draft";
  const siteName = place?.site.name ?? "";
  const elsewhere = (leaf.localizations ?? []).find(
    (entry) => entry.state === "enabled" && entry.site !== place?.site.handle,
  );
  const elsewhereName =
    elsewhere === undefined || schema === null
      ? null
      : (siteOf(schema, elsewhere.site)?.site.name ?? null);
  return (
    <section
      data-view="leaf.edit"
      data-loaded={form.leaf === undefined ? "no" : "yes"}
      className="flex flex-col gap-4"
    >
      <div className="flex flex-wrap items-center gap-3 border-b border-border-default pb-3">
        <ScreenHeading title={title} />
        <StatusBadge status={status} />
        <span className="text-base text-muted">{siteName}</span>
      </div>
      {status === "disabled" ? (
        <div className="flex flex-col items-start gap-2">
          <p className="text-base text-text">{t("sites.notEnabled", { site: siteName })}</p>
          {elsewhere === undefined || elsewhereName === null || leaf.leaf === undefined ? null : (
            <Link to={`/admin/sites/${elsewhere.site}/leaves/${leaf.leaf}`}>
              {t("sites.openVersion", { site: elsewhereName })}
            </Link>
          )}
        </div>
      ) : null}
    </section>
  );
}

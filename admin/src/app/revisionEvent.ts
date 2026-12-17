import type { ReadRevisionListOutput } from "../data/contract.gen";
import { siteOf, type SchemaDescription } from "../data/schema";
import { t, tEnum } from "../i18n";

export type RevisionRow = ReadRevisionListOutput.RevisionRow;

/**
 * What a revision records: its event, with "Restored from #{m}", "Copied from {site}" and "Updated
 * from {site}" (a save on another site that reached this one: a shared field, or the site this
 * site follows).
 */
export function revisionEvent(revision: RevisionRow, schema: SchemaDescription): string {
  const detail = revision.detail;
  if (revision.event === "restored" && typeof detail["from_revision"] === "number") {
    return t("revisions.restoredFrom", { m: detail["from_revision"] });
  }
  if (revision.event === "copied" && typeof detail["from_site"] === "string") {
    const site = detail["from_site"];
    return t("revisions.copiedFrom", { site: siteOf(schema, site)?.site.name ?? site });
  }
  if (revision.event === "updated" && typeof detail["synced_from"] === "string") {
    const site = detail["synced_from"];
    return t("revisions.event.updatedFrom", { site: siteOf(schema, site)?.site.name ?? site });
  }
  return tEnum("revision.event", revision.event);
}

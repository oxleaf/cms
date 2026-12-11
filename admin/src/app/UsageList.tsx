// The "Used in" list of the asset detail and of the "can't be deleted" dialogs (UX 5.7, 5.18): links
// to the places that use an item, the first 20, then "and {count} more" for the rest of the list.

import type { SchemaDescription } from "../data/schema";
import { schemaPathLabels } from "../form/validation/labels";
import { t, type Language } from "../i18n";
import { Link } from "../ui/Link";

/** How many places a "Used in" list links to; the rest is counted (owner decision 2026-12-11). */
export const USAGE_LIST_LIMIT = 20;

/** One place in a "Used in" list: its link and its text. */
export interface UsageEntry {
  key: string;
  to: string;
  label: string;
}

/**
 * A usage's field path as labels joined by " › " ("Blocks › Call to action › Link"), read from its
 * schema path, so no document of the referencing leaf is needed.
 */
export function usageLabel(
  schema: SchemaDescription | null,
  contentType: string,
  schemaPath: string,
  language: Language,
): string {
  if (schema === null) return schemaPath;
  return schemaPathLabels(schemaPath, schema, contentType, language).join(" › ");
}

/**
 * The list itself: the first 20 entries as links, then "and {count} more" when the list holds more.
 * The entries are the places the user may view; a count of every usage stands above the list.
 */
export function UsageList({ entries }: { entries: readonly UsageEntry[] }) {
  const more = entries.length - USAGE_LIST_LIMIT;
  return (
    <>
      <ul className="flex flex-col gap-1">
        {entries.slice(0, USAGE_LIST_LIMIT).map((entry) => (
          <li key={entry.key}>
            <Link to={entry.to}>{entry.label}</Link>
          </li>
        ))}
      </ul>
      {more > 0 ? <p className="text-base text-muted">{t("usage.more", { count: more })}</p> : null}
    </>
  );
}

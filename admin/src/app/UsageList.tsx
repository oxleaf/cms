// The "Used in" list of the asset detail and of the "can't be deleted" dialogs (UX 5.7, 5.18): links
// to the places that use an item, the first 20, then "and {count} more" for the rest of the list.

import type { SchemaDescription } from "../data/schema";
import { schemaPathLabels } from "../form/validation/labels";
import { t, type Language } from "../i18n";
import { Link } from "../ui/Link";

/** How many places a "Used in" list links to; the rest is counted (owner decision 2026-12-11). */
export const USAGE_LIST_LIMIT = 20;

/** One link of a "Used in" list: its target, its text, and the place (leaf on a site) it is in. */
export interface UsageEntry {
  key: string;
  to: string;
  label: string;
  /** The place the link is in when a place has a link per field; the key when it is left out. */
  place?: string;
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
 * The list itself: the first 20 entries as links, then "and {count} more" for the places they leave
 * out. The entries are those the user may view. `total`, when given, counts every place, also
 * those the server left out of `entries` and those the user may not view: then {count} is `total`
 * minus the places the links cover. Without it, {count} is the entries beyond the first 20.
 */
export function UsageList({ entries, total }: { entries: readonly UsageEntry[]; total?: number }) {
  const shown = entries.slice(0, USAGE_LIST_LIMIT);
  const more =
    total === undefined
      ? entries.length - USAGE_LIST_LIMIT
      : total - new Set(shown.map((entry) => entry.place ?? entry.key)).size;
  return (
    <>
      <ul className="flex flex-col gap-1">
        {shown.map((entry) => (
          <li key={entry.key}>
            <Link to={entry.to}>{entry.label}</Link>
          </li>
        ))}
      </ul>
      {more > 0 ? <p className="text-base text-muted">{t("usage.more", { count: more })}</p> : null}
    </>
  );
}

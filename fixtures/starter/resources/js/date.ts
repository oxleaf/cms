/** A publication time as a date in the site's language, or the empty string when there is none. */
export function formatDate(at: string | null, locale: string): string {
  if (at === null) return "";
  return new Intl.DateTimeFormat(locale, { dateStyle: "long", timeZone: "UTC" }).format(
    new Date(at),
  );
}

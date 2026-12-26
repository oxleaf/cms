// Dates, numbers and sizes in the admin language: `en` formats as `en-GB`, `nl` as `nl-NL`. Every
// function takes an optional time zone; without one the browser's zone is used. No component calls
// `Intl` or `toLocaleString` itself.

import { currentLanguage } from "./index";

function locale(): string {
  return currentLanguage() === "nl" ? "nl-NL" : "en-GB";
}

function dateTime(options: Intl.DateTimeFormatOptions, tz?: string): Intl.DateTimeFormat {
  return new Intl.DateTimeFormat(
    locale(),
    tz === undefined ? options : { ...options, timeZone: tz },
  );
}

/** "8 Dec 2026, 10:00" / "8 dec 2026, 10:00". */
export function formatDateTime(iso: string, tz?: string): string {
  return dateTime({ dateStyle: "medium", timeStyle: "short" }, tz).format(new Date(iso));
}

/** "8 Dec, 10:00" / "8 dec, 10:00"; with the year when that is not the year of `now`. */
export function formatDateTimeShort(iso: string, now: Date = new Date(), tz?: string): string {
  const year = dateTime({ year: "numeric" }, tz);
  if (year.format(new Date(iso)) !== year.format(now)) return formatDateTime(iso, tz);
  return dateTime(
    { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" },
    tz,
  ).format(new Date(iso));
}

/** "8 Dec 2026" / "8 dec 2026". */
export function formatDate(iso: string, tz?: string): string {
  return dateTime({ dateStyle: "medium" }, tz).format(new Date(iso));
}

/** "13:00". */
export function formatTime(iso: string, tz?: string): string {
  return dateTime({ timeStyle: "short" }, tz).format(new Date(iso));
}

/** "1,234" / "1.234". */
export function formatNumber(n: number): string {
  return new Intl.NumberFormat(locale()).format(n);
}

const KB = 1024;
const MB = KB * KB;

/** Below 1 MB in whole KB ("412 KB"); from 1 MB in MB with one decimal ("1.2 MB" / "1,2 MB"). */
export function formatFileSize(bytes: number): string {
  if (bytes < MB) return `${formatNumber(Math.round(bytes / KB))} KB`;
  const megabytes = new Intl.NumberFormat(locale(), {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(bytes / MB);
  return `${megabytes} MB`;
}

/** "2400 × 1600". */
export function formatDimensions(width: number, height: number): string {
  return `${String(width)} × ${String(height)}`;
}

const DAY_MS = 24 * 60 * 60 * 1000;

/** The whole days from `now` to `iso`, rounded down, never below 0 (token expiry, "Purged in"). */
export function wholeDaysUntil(iso: string, now: string | Date): number {
  const from = typeof now === "string" ? new Date(now).getTime() : now.getTime();
  return Math.max(0, Math.floor((new Date(iso).getTime() - from) / DAY_MS));
}

// The value rules the server applies to the input of a write, in the browser: what a string, a
// number, a date, an email, a URL or a phone number must look like.

/** Whether a code unit is one a string may not hold: U+0000 to U+0008, U+000B, U+000C, U+000E to U+001F, U+007F. */
function isControl(code: number): boolean {
  return (
    code <= 0x08 ||
    code === 0x0b ||
    code === 0x0c ||
    (code >= 0x0e && code <= 0x1f) ||
    code === 0x7f
  );
}

/** Whether a text holds a character that no string in a document may hold. */
export function hasControlCharacter(text: string): boolean {
  for (let index = 0; index < text.length; index += 1) {
    if (isControl(text.charCodeAt(index))) return true;
  }
  return false;
}

/** The number of Unicode scalar values (code points) of a text. */
export function codePoints(text: string): number {
  let count = 0;
  for (const _ of text) count += 1;
  return count;
}

/** Without leading and trailing tabs, line breaks and spaces. */
export function trimBlank(text: string): string {
  return text.replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, "");
}

/** Whether a text has no character other than tab, line feed, carriage return and space. */
export function isBlank(text: string): boolean {
  return /^[\t\n\r ]*$/.test(text);
}

const UUID = /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/;

/** A UUID string in any letter case, in lower case; `null` for anything else. */
export function identifier(value: unknown): string | null {
  return typeof value === "string" && UUID.test(value) ? value.toLowerCase() : null;
}

/** The largest integer a JSON number holds without loss. */
const MAX_SAFE = 9_007_199_254_740_991;

/** An integer: a JSON number with a zero fractional part inside the integer range. */
export function integer(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && Math.abs(value) <= MAX_SAFE
    ? value
    : null;
}

/** A decimal: any finite JSON number. */
export function decimal(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

const EMAIL_LOCAL = /^[a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+$/;
const EMAIL_LABEL = /^[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$/;

/** The email rule: at most 254 characters after trimming, and the grammar of `input type=email`. */
export function validEmail(text: string): boolean {
  const email = trimBlank(text);
  if (email === "" || codePoints(email) > 254) return false;
  const at = email.indexOf("@");
  if (at <= 0 || at !== email.lastIndexOf("@")) return false;
  const local = email.slice(0, at);
  const domain = email.slice(at + 1);
  return EMAIL_LOCAL.test(local) && domain.split(".").every((label) => EMAIL_LABEL.test(label));
}

const MAX_URL_CHARS = 2048;

function validUrlChars(text: string): boolean {
  return codePoints(text) <= MAX_URL_CHARS && !/[\p{White_Space}\p{Cc}]/u.test(text);
}

/** A non-empty query or fragment appended to a resolved page path. */
export function validSuffix(text: string): boolean {
  return /^[?#]/.test(text) && text.length > 1 && validUrlChars(text);
}

/**
 * A same-page fragment, or a trimmed URL: at most 2,048 characters, no whitespace or control character,
 * one of `schemes` followed by `://` at the start (ASCII letters in any case), and the WHATWG URL
 * parser gives a URL with a non-empty host.
 */
export function validUrl(text: string, schemes: readonly string[]): boolean {
  if (text.startsWith("#")) return validSuffix(text);
  if (!validUrlChars(text)) return false;
  const lower = text.toLowerCase();
  if (!schemes.some((scheme) => lower.startsWith(`${scheme.toLowerCase()}://`))) return false;
  try {
    return new URL(text).hostname !== "";
  } catch {
    return false;
  }
}

/** The phone rule: only digits, spaces, `+`, `-`, `(` and `)`, with 6 to 20 digits. */
export function validPhone(text: string): boolean {
  if (!/^[0-9 +\-()]*$/.test(text)) return false;
  const digits = text.replace(/[^0-9]/g, "").length;
  return digits >= 6 && digits <= 20;
}

const DATE_TIME =
  /^(\d{4})-(\d{2})-(\d{2})[Tt](\d{2}):(\d{2}):(\d{2})(\.\d+)?(?:([Zz])|([+-])(\d{2}):(\d{2}))$/;
const DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

function daysIn(year: number, month: number): number {
  return new Date(Date.UTC(year, month, 0)).getUTCDate();
}

function validCalendarDate(year: number, month: number, day: number): boolean {
  return month >= 1 && month <= 12 && day >= 1 && day <= daysIn(year, month);
}

/** The last instant a date-time may hold, in UTC. */
const LAST_INSTANT = Date.UTC(9999, 11, 30, 22, 0, 0);

/**
 * An RFC 3339 date-time with `Z` or a numeric offset, a year from 0001 to 9999 as given and in UTC,
 * no later than 9999-12-30T22:00:00Z, as the stored UTC string with whole seconds; `null` for
 * anything else.
 */
export function parseDateTime(text: string): string | null {
  const match = DATE_TIME.exec(text);
  if (match === null) return null;
  const [year, month, day, hour, minute, second] = match.slice(1, 7).map(Number) as [
    number,
    number,
    number,
    number,
    number,
    number,
  ];
  if (year < 1 || !validCalendarDate(year, month, day)) return null;
  if (hour > 23 || minute > 59 || second > 59) return null;
  let offset = 0;
  if (match[8] === undefined) {
    const offsetHours = Number(match[10]);
    const offsetMinutes = Number(match[11]);
    if (offsetHours > 23 || offsetMinutes > 59) return null;
    offset = (offsetHours * 60 + offsetMinutes) * (match[9] === "-" ? -1 : 1);
  }
  const local = new Date(0);
  local.setUTCFullYear(year, month - 1, day);
  local.setUTCHours(hour, minute, second, 0);
  const instant = local.getTime() - offset * 60_000;
  const utc = new Date(instant);
  const utcYear = utc.getUTCFullYear();
  if (utcYear < 1 || utcYear > 9999 || instant > LAST_INSTANT) return null;
  return `${utc.toISOString().slice(0, 19)}Z`;
}

/** A calendar date `YYYY-MM-DD` from 0001-01-01 to 9999-12-30; `null` for anything else. */
export function parseDate(text: string): string | null {
  const match = DATE.exec(text);
  if (match === null) return null;
  const [year, month, day] = match.slice(1, 4).map(Number) as [number, number, number];
  if (year < 1 || !validCalendarDate(year, month, day)) return null;
  if (year === 9999 && month === 12 && day === 31) return null;
  return text;
}

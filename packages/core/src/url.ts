/** Which URLs `sanitizeUrl` lets through: `link` adds fragments, paths, `mailto:` and `tel:`. */
export type UrlPolicy = "link" | "web";

const SCHEME = /^[A-Za-z][A-Za-z0-9+.-]*:/;
const CONTROL = /[\u0000-\u001f\u007f]/;

function isEdge(char: string): boolean {
  return char.charCodeAt(0) <= 0x20;
}

/**
 * The cleaned URL when the policy allows it, else null.
 *
 * Tabs, line feeds and carriage returns are removed anywhere, and characters at or below U+0020
 * at either end. What is left must hold no control character, and is then a fragment or a
 * same-origin path (policy `link` only), or starts with an allowed scheme, compared without
 * regard to case: `http` and `https`, and for `link` also `mailto` and `tel`. The result is the
 * cleaned input, not re-encoded.
 */
export function sanitizeUrl(url: string, policy: UrlPolicy): string | null {
  if (typeof url !== "string") return null;
  let cleaned = url.replace(/[\t\n\r]/g, "");
  let start = 0;
  let end = cleaned.length;
  while (start < end && isEdge(cleaned[start] as string)) start += 1;
  while (end > start && isEdge(cleaned[end - 1] as string)) end -= 1;
  cleaned = cleaned.slice(start, end);
  if (cleaned === "" || CONTROL.test(cleaned)) return null;
  if (policy === "link") {
    if (cleaned.startsWith("#")) return cleaned;
    if (cleaned.startsWith("/") && cleaned[1] !== "/" && cleaned[1] !== "\\") return cleaned;
  }
  const scheme = SCHEME.exec(cleaned)?.[0].slice(0, -1).toLowerCase();
  if (scheme === undefined) return null;
  const allowed =
    scheme === "http" ||
    scheme === "https" ||
    (policy === "link" && (scheme === "mailto" || scheme === "tel"));
  return allowed ? cleaned : null;
}

/** A query or fragment cannot replace a page's path, even in an unsaved preview. */
export function validSuffix(value: string): boolean {
  return (
    /^[?#]/.test(value) &&
    value.length > 1 &&
    !/[\p{White_Space}\p{Cc}]/u.test(value) &&
    [...value].length <= 2048
  );
}

export function pageHref(href: string | undefined, suffix: unknown): string | undefined {
  if (href === undefined || suffix === undefined || suffix === null || suffix === "") return href;
  return typeof suffix === "string" && validSuffix(suffix) ? href + suffix : undefined;
}

/** `tel:` and the digits of a phone number, with a leading `+` kept. */
export function telHref(phone: string): string {
  const plus = phone.trimStart().startsWith("+") ? "+" : "";
  return `tel:${plus}${phone.replace(/[^0-9]/g, "")}`;
}

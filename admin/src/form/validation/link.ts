import { identifier, trimBlank, validEmail, validPhone, validSuffix, validUrl } from "./rules";

export const LINK_TYPES = ["page", "url", "email", "phone", "asset"] as const;
export type LinkType = (typeof LINK_TYPES)[number];

interface ParsedLink {
  type: LinkType;
  target: string | null;
  suffix: string | null;
  text: string | null;
}

/** Link fields and marks share the same target rules. A mark ignores the text member. */
export function parseLink(
  object: Record<string, unknown>,
  withText = true,
): ParsedLink | "malformed" {
  const type = LINK_TYPES.find((candidate) => candidate === object["type"]);
  if (type === undefined) return "malformed";
  const text = withText ? object["text"] : undefined;
  if (text !== null && text !== undefined && typeof text !== "string") return "malformed";
  if (
    (type === "page" || type === "url" || type === "asset") &&
    object["new_tab"] !== undefined &&
    typeof object["new_tab"] !== "boolean"
  )
    return "malformed";

  const suffix = type === "page" ? object["suffix"] : undefined;
  if (suffix !== null && suffix !== undefined && typeof suffix !== "string") return "malformed";
  const raw = object[type === "page" ? "leaf" : type];
  let target: string | null = null;
  if (raw !== null && raw !== undefined && raw !== "") {
    if (typeof raw !== "string") return "malformed";
    if (type === "page" || type === "asset") {
      target = identifier(raw);
      if (target === null || target === "00000000-0000-0000-0000-000000000000") return "malformed";
    } else {
      target = trimBlank(raw) || null;
    }
  }
  return { type, target, suffix: trimBlank(suffix ?? "") || null, text: text || null };
}

/** A resource redirect takes a path or a full URL, never a fragment by itself. */
export function linkTargetProblem(
  link: ParsedLink,
  schemes: readonly string[],
  acceptsPath = false,
): string | null {
  const { type, target, suffix } = link;
  if (target === null) return null;
  switch (type) {
    case "page":
      return suffix === null || validSuffix(suffix) ? null : "validation.urlSuffix";
    case "url":
      if (acceptsPath && /^\/(?![/\\])\S*$/.test(target)) return null;
      if (validUrl(target, schemes) && !(acceptsPath && target.startsWith("#"))) return null;
      return acceptsPath ? "redirect.targetInvalid" : "validation.url";
    case "email":
      return validEmail(target) ? null : "validation.email";
    case "phone":
      return validPhone(target) ? null : "validation.phone";
    default:
      return null;
  }
}

export function markProblem(
  value: Record<string, unknown>,
  schemes: readonly string[],
): string | null {
  const link = parseLink(value, false);
  return link === "malformed" || link.target === null
    ? "validation.type"
    : linkTargetProblem(link, schemes);
}

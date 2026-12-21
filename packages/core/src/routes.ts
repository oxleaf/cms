import type { LeafMeta } from "./types.js";

/**
 * Build a link using the route pattern selected for this leaf's site.
 * Pass integers above Number.MAX_SAFE_INTEGER as decimal strings to preserve all digits.
 */
export function routeHref(
  leaf: Pick<LeafMeta, "href" | "routes" | "route_patterns">,
  name: string,
  params: Readonly<Record<string, string | number>> = {},
): string | null {
  if (leaf.href === null) return null;
  if (leaf.routes && Object.hasOwn(leaf.routes, name)) return leaf.routes[name]!;
  if (!leaf.route_patterns || !Object.hasOwn(leaf.route_patterns, name)) return null;

  const pattern = leaf.route_patterns[name]!;
  let result = leaf.href.endsWith("/") ? leaf.href : leaf.href + "/";
  let offset = 0;
  for (const match of pattern.matchAll(/\{([a-z][a-z0-9_]*)(?::(int|slug))?\}/g)) {
    const key = match[1]!;
    if (!Object.hasOwn(params, key)) return null;
    const value = params[key];
    if (typeof value !== "string" && !(typeof value === "number" && Number.isSafeInteger(value))) {
      return null;
    }
    const text = String(value);
    const valid = match[2] === "int" ? /^(?:0|[1-9][0-9]{0,17})$/ : /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
    if (!valid.test(text)) return null;
    result += pattern.slice(offset, match.index) + text;
    offset = match.index + match[0].length;
  }
  return result + pattern.slice(offset);
}

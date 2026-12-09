import { isObject, own, string } from "./json.js";
import type { OgImage, SeoProps } from "./types.js";

function origin(url: string | null): string {
  if (url === null) return "";
  try {
    return new URL(url).origin;
  } catch {
    return "";
  }
}

function ogImage(
  asset: unknown,
  transform: string | null,
  canonical: string | null,
): OgImage | null {
  if (!isObject(asset) || asset["kind"] !== "image" || typeof asset["url"] !== "string") {
    return null;
  }
  const t = transform === null ? undefined : own(own(asset, "transforms"), transform);
  const number = (value: unknown) => (typeof value === "number" ? value : null);
  let url: string;
  let width: number | null;
  let height: number | null;
  if (isObject(t) && typeof t["src"] === "string") {
    url = t["src"];
    width = number(t["width"]);
    height = number(t["height"]);
  } else {
    url = asset["url"];
    width = number(asset["width"]);
    height = number(asset["height"]);
  }
  if (url.startsWith("/")) url = `${origin(canonical)}${url}`;
  return { url, width, height, alt: string(asset["alt"]) ?? "" };
}

/**
 * The SEO values of a page. The title is the meta title without surrounding white space when that
 * is not empty, else the leaf's title; the description is the meta description, trimmed the same
 * way, or null. The robots rule is `"noindex"` when the Seo field hides the page or the props are
 * preview props. The sharing image comes from an image asset: the given transform when the asset
 * has it, else the original, with the asset's alt text; a URL that starts with `/` gets the origin
 * of `canonical` in front.
 */
export function deriveSeo(input: {
  title: string;
  canonical: string | null;
  preview: boolean;
  seo: Record<string, unknown> | null;
  og_image_transform: string | null;
}): SeoProps {
  const seo = isObject(input.seo) ? input.seo : null;
  const text = (key: string) => {
    const value = string(own(seo, key))?.trim();
    return value === undefined || value === "" ? null : value;
  };
  const canonical = input.canonical ?? null;
  return {
    title: text("meta_title") ?? input.title,
    description: text("meta_description"),
    canonical,
    robots: own(seo, "no_index") === true || input.preview === true ? "noindex" : null,
    og_image: ogImage(own(seo, "og_image"), input.og_image_transform ?? null, canonical),
  };
}

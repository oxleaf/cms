import { isObject, own, string } from "./json.js";
import type { AssetRef } from "./types.js";

/** How an image is rendered. */
export interface ImageOptions {
  /** A transform handle; the original is used when the asset does not have it. */
  transform?: string;
  /** The `sizes` attribute; used only with a `srcset`. */
  sizes?: string;
  /** Default `"lazy"`. */
  loading?: "lazy" | "eager";
}

/** The attributes of an image's elements. */
export interface ImageMarkup {
  /** One `<source>` per entry, inside a `<picture>`; `[]` means no `<picture>`. */
  sources: { type: string; srcset: string; sizes?: string }[];
  img: {
    src: string;
    srcset?: string;
    sizes?: string;
    width?: number;
    height?: number;
    alt: string;
    loading: "lazy" | "eager";
  };
}

function size(width: unknown, height: unknown): { width?: number; height?: number } {
  return {
    ...(typeof width === "number" ? { width } : {}),
    ...(typeof height === "number" ? { height } : {}),
  };
}

/**
 * The markup of an image asset, or null for no asset or one that is not an image.
 *
 * With a transform the asset has, the `img` carries the transform's `src`, size and the `srcset`
 * of its fallback format (the last source); when the transform has more formats, each other one
 * becomes a `<source>` of a `<picture>`. Without it the `img` shows the original at its intrinsic
 * size.
 */
export function imageMarkup(
  asset: AssetRef | null | undefined,
  options: ImageOptions = {},
): ImageMarkup | null {
  if (!isObject(asset) || asset["kind"] !== "image") return null;
  const loading = options.loading === "eager" ? "eager" : "lazy";
  const alt = string(asset["alt"]) ?? "";
  const t =
    options.transform === undefined ? undefined : own(own(asset, "transforms"), options.transform);
  const sources = isObject(t) && Array.isArray(t["sources"]) ? (t["sources"] as unknown[]) : [];
  const fallback = string(own(sources[sources.length - 1], "srcset"));

  if (isObject(t) && fallback !== undefined) {
    const sizes = options.sizes === undefined ? {} : { sizes: options.sizes };
    const others = sources.slice(0, -1).flatMap((source) => {
      const type = string(own(source, "type"));
      const srcset = string(own(source, "srcset"));
      return type === undefined || srcset === undefined ? [] : [{ type, srcset, ...sizes }];
    });
    return {
      sources: others,
      img: {
        src: string(t["src"]) ?? "",
        srcset: fallback,
        ...sizes,
        ...size(t["width"], t["height"]),
        alt,
        loading,
      },
    };
  }

  return {
    sources: [],
    img: {
      src: string(asset["url"]) ?? "",
      ...size(asset["width"], asset["height"]),
      alt,
      loading,
    },
  };
}

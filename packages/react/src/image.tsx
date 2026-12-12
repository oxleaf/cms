import { imageMarkup, type AssetRef, type ImageOptions } from "@oxleaf/core";
import type { JSX } from "react";

/** The props of `OxleafImage`. */
export interface OxleafImageProps {
  asset: AssetRef | null | undefined;
  transform?: string;
  sizes?: string;
  loading?: "lazy" | "eager";
  /** The class of the `img`. */
  className?: string;
}

/**
 * Renders an image asset: an `img` with the transform's `src`, `srcset` and size when the asset
 * has the transform, inside a `picture` when the transform has more than one format; else the
 * original. `className` goes to the `img`. It renders nothing for no asset or one that is not an
 * image.
 */
export function OxleafImage({
  asset,
  transform,
  sizes,
  loading,
  className,
}: OxleafImageProps): JSX.Element | null {
  const options: ImageOptions = {};
  if (transform !== undefined) options.transform = transform;
  if (sizes !== undefined) options.sizes = sizes;
  if (loading !== undefined) options.loading = loading;
  const markup = imageMarkup(asset, options);
  if (markup === null) return null;
  const img = markup.img;
  const element = (
    <img
      src={img.src || undefined}
      srcSet={img.srcset}
      sizes={img.sizes}
      width={img.width}
      height={img.height}
      alt={img.alt}
      className={className}
      loading={img.loading}
    />
  );
  if (markup.sources.length === 0) return element;
  return (
    <picture>
      {markup.sources.map((source) => (
        <source key={source.type} type={source.type} srcSet={source.srcset} sizes={source.sizes} />
      ))}
      {element}
    </picture>
  );
}

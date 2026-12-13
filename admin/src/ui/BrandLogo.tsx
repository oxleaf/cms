import markUrl from "@brand/favicon.svg";
import logoDarkUrl from "@brand/oxleaf-logo-dark.svg";
import logoUrl from "@brand/oxleaf-logo.svg";

/** The lockup's aspect ratio: 740 by 220. */
const ASPECT = 740 / 220;

/**
 * The horizontal lockup of the sign-in screens and the sidebar's brand row: one image per theme,
 * the other hidden by CSS.
 */
export function BrandLogo({ height = 40 }: { height?: number }) {
  const width = Math.round(height * ASPECT);
  // The stylesheet's reset gives images `height: auto`, which would size the lockup by its rounded
  // width; the height stays exact and the width follows the file's aspect ratio.
  const size = { height, width: "auto" };
  return (
    <>
      <img
        data-brand="logo-light"
        src={logoUrl}
        alt=""
        height={height}
        width={width}
        style={size}
      />
      <img
        data-brand="logo-dark"
        src={logoDarkUrl}
        alt=""
        height={height}
        width={width}
        style={size}
      />
    </>
  );
}

/**
 * The symbol of the collapsed sidebar: `favicon.svg`, the only symbol file in the Optical Small
 * geometry that small sizes need (brand.md 6). Its colours suit both themes.
 */
export function BrandMark({ size = 20 }: { size?: number }) {
  return <img data-brand="mark" src={markUrl} alt="" height={size} width={size} />;
}

import headerDarkUrl from "@brand/oxleaf-header-dark.svg";
import headerUrl from "@brand/oxleaf-header.svg";
import logoDarkUrl from "@brand/oxleaf-logo-dark.svg";
import logoUrl from "@brand/oxleaf-logo.svg";
import markDarkUrl from "@brand/oxleaf-mark-small-inverse.svg";
import markUrl from "@brand/oxleaf-mark-small.svg";

/** Both optical sizes of the Flow B lockup share this view box. */
const ASPECT = 700.6 / 158;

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
        src={height <= 24 ? headerUrl : logoUrl}
        alt=""
        height={height}
        width={width}
        style={size}
      />
      <img
        data-brand="logo-dark"
        src={height <= 24 ? headerDarkUrl : logoDarkUrl}
        alt=""
        height={height}
        width={width}
        style={size}
      />
    </>
  );
}

/** Follow the admin theme even when it differs from the browser colour scheme. */
export function BrandMark({ size = 20 }: { size?: number }) {
  return (
    <>
      <img data-brand="mark-light" src={markUrl} alt="" height={size} width={size} />
      <img data-brand="mark-dark" src={markDarkUrl} alt="" height={size} width={size} />
    </>
  );
}

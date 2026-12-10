import logoDarkUrl from "@brand/oxleaf-logo-dark.svg";
import logoUrl from "@brand/oxleaf-logo.svg";

/** The lockup's aspect ratio: 740 by 220. */
const ASPECT = 740 / 220;

/** The horizontal lockup of the sign-in screens: one image per theme, the other hidden by CSS. */
export function BrandLogo({ height = 40 }: { height?: number }) {
  const width = Math.round(height * ASPECT);
  return (
    <>
      <img data-brand="logo-light" src={logoUrl} alt="" height={height} width={width} />
      <img data-brand="logo-dark" src={logoDarkUrl} alt="" height={height} width={width} />
    </>
  );
}

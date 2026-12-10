import type { ViewProps } from "../app/views";
import { BrandLogo } from "../ui/BrandLogo";

/** The view `auth.reset`. */
export default function View({ props }: ViewProps) {
  return (
    <section data-view="auth.reset" data-props={Object.keys(props).length}>
      <BrandLogo />
    </section>
  );
}

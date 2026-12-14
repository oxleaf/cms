import { useSite, useStrings } from "@oxleaf/react";
import { OxleafLink } from "@oxleaf/react/inertia";

import SiteLayout from "../components/SiteLayout";

export default function NotFound() {
  const site = useSite();
  const t = useStrings();
  const home = new URL(site.url).pathname;

  return (
    <SiteLayout>
      <h1 className="mb-4 text-4xl font-semibold">{t("not_found.title")}</h1>
      <OxleafLink href={home} className="underline">
        {t("not_found.home")}
      </OxleafLink>
    </SiteLayout>
  );
}

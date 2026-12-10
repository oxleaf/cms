import { useEffect } from "react";
import { t } from "../i18n";

/** Sets `document.title` to "{screen title} · Oxleaf", or with the site name on a site's screen. */
export function useDocumentTitle(screen: string, site?: string): void {
  useEffect(() => {
    document.title =
      site === undefined
        ? t("document.title", { screen })
        : t("document.titleSite", { screen, site });
  }, [screen, site]);
}

// The current site: the site of the screen's URL, else the stored last used site, else the first
// site the user may access. The sidebar shows its panels and the switcher names it.

import { useSession } from "../data/session";
import { siteOf, useSchema, type SchemaDescription, type SitePlace } from "../data/schema";
import type { SessionData } from "../data/session";
import { useAdminRouter } from "./adminRouter";

/** The current site, from the screen's site, the last used site and the accessible sites. */
export function currentSite(
  schema: SchemaDescription | null,
  session: SessionData | null,
  screenSite: string | undefined,
): SitePlace | null {
  if (schema === null) return null;
  const accessible = (handle: string | null | undefined): SitePlace | null => {
    if (handle === null || handle === undefined) return null;
    const place = siteOf(schema, handle);
    if (place === null) return null;
    if (session !== null && !session.access.sites.some((entry) => entry.site === handle)) {
      return null;
    }
    return place;
  };
  const first = session?.access.sites.find((entry) => entry.panels.length > 0)?.site;
  return (
    accessible(screenSite) ??
    accessible(session?.ui_state.last_site) ??
    accessible(first) ??
    accessible(schema.site_groups[0]?.sites[0]?.handle)
  );
}

/** The current site of the app. */
export function useCurrentSite(): SitePlace | null {
  const schema = useSchema();
  const session = useSession();
  const screen = useAdminRouter().useScreen();
  return currentSite(schema, session, screen.params["site"]);
}

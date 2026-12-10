// What the signed-in user may do, read from the session context. The server authorizes every
// action again; these answers only decide which controls the admin shows.

import type { SessionData } from "../data/session";

export type LeafAction = "view" | "edit" | "translate" | "publish" | "delete" | "move";

type SiteAccess = SessionData["access"]["sites"][number];

/** The user's access on a site, or `null` when the user may not access it. */
export function siteAccess(session: SessionData | null, site: string): SiteAccess | null {
  return session?.access.sites.find((entry) => entry.site === site) ?? null;
}

/** The handles of the panels the user may view on a site, in declared order. */
export function viewablePanels(session: SessionData | null, site: string): readonly string[] {
  return siteAccess(session, site)?.panels.map((panel) => panel.panel) ?? [];
}

/** The leaf actions the user holds in a panel of a site. */
export function panelActions(
  session: SessionData | null,
  site: string,
  panel: string,
): readonly LeafAction[] {
  return (
    siteAccess(session, site)?.panels.find((entry) => entry.panel === panel)?.leaf_actions ?? []
  );
}

/** Whether the user holds a leaf action in a panel of a site. */
export function mayInPanel(
  session: SessionData | null,
  site: string,
  panel: string,
  action: LeafAction,
): boolean {
  return panelActions(session, site, panel).includes(action);
}

/** Whether the user holds an install-wide capability. */
export function hasCapability(session: SessionData | null, capability: string): boolean {
  return session?.access.capabilities.includes(capability) ?? false;
}

/** Whether the user holds a scoped capability on a site. */
export function hasSiteCapability(
  session: SessionData | null,
  site: string,
  capability: string,
): boolean {
  return siteAccess(session, site)?.capabilities.includes(capability) ?? false;
}

/** Whether the user may open the trash: `delete` on some site, or `assets.delete`. */
export function mayOpenTrash(session: SessionData | null): boolean {
  if (session === null) return false;
  return (
    hasCapability(session, "assets.delete") ||
    session.access.sites.some((entry) => entry.leaf_actions.includes("delete"))
  );
}

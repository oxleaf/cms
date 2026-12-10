// The last query of each list panel in this browser session, so the breadcrumb back to a panel
// returns to the page, filters and sort the user left.

const KEY = "oxleaf.panelQuery";

function read(): Record<string, string> {
  try {
    const parsed: unknown = JSON.parse(window.sessionStorage.getItem(KEY) ?? "{}");
    return typeof parsed === "object" && parsed !== null ? (parsed as Record<string, string>) : {};
  } catch {
    return {};
  }
}

/** Remembers the query (`?page=2`, or the empty string) of a panel on a site. */
export function rememberPanelQuery(site: string, panel: string, search: string): void {
  try {
    const all = read();
    all[`${site}/${panel}`] = search;
    window.sessionStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // Storage is unavailable: the breadcrumb links to the panel without a query.
  }
}

/** The URL of a panel with its remembered query. */
export function panelUrl(site: string, panel: string): string {
  const search = read()[`${site}/${panel}`] ?? "";
  return `/admin/sites/${site}/panels/${panel}${search}`;
}

/** A query string from query parameters, without empty values: `?page=2` or the empty string. */
export function searchOf(query: Readonly<Record<string, string>>): string {
  const params = new URLSearchParams();
  for (const [name, value] of Object.entries(query)) {
    if (value !== "") params.set(name, value);
  }
  const text = params.toString();
  return text === "" ? "" : `?${text}`;
}

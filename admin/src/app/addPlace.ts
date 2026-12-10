/** Where "Add {content type}" creates a leaf: under a leaf, or at the data root. */
export type AddPlace = { readonly leaf: string } | { readonly root: "data" };

/**
 * The `parent` prop of a list panel (admin-architecture 4.3), or `null` when the panel's path
 * names no leaf and nothing can be added.
 */
export function addPlace(value: unknown): AddPlace | null {
  if (typeof value !== "object" || value === null) return null;
  const leaf = (value as { leaf?: unknown }).leaf;
  if (typeof leaf === "string") return { leaf };
  return (value as { root?: unknown }).root === "data" ? { root: "data" } : null;
}

/** The create screen's URL for a leaf of `type` at `place`: without `parent` at the data root. */
export function createUrl(site: string, type: string, place: AddPlace): string {
  const base = `/admin/sites/${site}/leaves/new?type=${type}`;
  return "leaf" in place ? `${base}&parent=${place.leaf}` : base;
}

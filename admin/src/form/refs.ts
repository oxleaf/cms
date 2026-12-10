// The reference store of a form: what it shows for referenced leaves and assets.

/** What a form shows for a referenced leaf: one hit of `leaf_search` on the form's site. */
export interface LeafSummary {
  leaf?: string;
  title?: string;
  content_type?: string;
  path?: string | null;
  status?: string;
  [key: string]: unknown;
}

/** What a form shows for a referenced asset: one row of `asset_list`. */
export interface AssetSummary {
  asset?: string;
  filename?: string;
  kind?: string;
  thumbnail_url?: string | null;
  alt?: string | null;
  [key: string]: unknown;
}

/**
 * One store per form. `null` means a missing item: the identifier is unknown, purged, in the trash
 * or of another site group.
 */
export interface RefStore {
  leaves: Map<string, LeafSummary | null>;
  assets: Map<string, AssetSummary | null>;
}

/** The `refs` prop of a screen, or the output of `ref_summaries`. */
export interface RefSeed {
  leaves?: Readonly<Record<string, unknown>>;
  assets?: Readonly<Record<string, unknown>>;
}

function entries<T>(record: Readonly<Record<string, unknown>> | undefined): [string, T | null][] {
  return Object.entries(record ?? {}).map(([id, value]) => [
    id,
    typeof value === "object" && value !== null ? (value as T) : null,
  ]);
}

/** A store seeded with `seed`. */
export function createRefStore(seed: RefSeed = {}): RefStore {
  return {
    leaves: new Map(entries<LeafSummary>(seed.leaves)),
    assets: new Map(entries<AssetSummary>(seed.assets)),
  };
}

/** Adds the entries of `seed` to `store`, replacing entries with the same identifier. */
export function addToRefStore(store: RefStore, seed: RefSeed): void {
  for (const [id, value] of entries<LeafSummary>(seed.leaves)) store.leaves.set(id, value);
  for (const [id, value] of entries<AssetSummary>(seed.assets)) store.assets.set(id, value);
}

/** An asset as `asset_list`, `asset_get` and the asset actions return it, as far as a summary reads it. */
interface AssetLike {
  id: string;
  filename: string;
  folder?: string;
  kind?: string;
  media_type?: string;
  width?: number | null;
  height?: number | null;
  url?: string;
  thumbnail_url?: string | null;
  meta?: Readonly<Record<string, { alt?: string; title?: string } | undefined>>;
}

/** The summary of an asset on a site, as `ref_summaries` gives it. */
export function assetSummaryOf(asset: AssetLike, site: string): AssetSummary {
  const meta = asset.meta?.[site];
  return {
    asset: asset.id,
    filename: asset.filename,
    folder: asset.folder,
    kind: asset.kind,
    media_type: asset.media_type,
    width: asset.width ?? null,
    height: asset.height ?? null,
    url: asset.url,
    thumbnail_url: asset.thumbnail_url ?? null,
    alt: meta?.alt ?? null,
    title: meta?.title ?? null,
  };
}

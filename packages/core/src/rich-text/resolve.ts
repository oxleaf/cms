import { idKey, isObject, nonEmpty, own, string, type JsonObject } from "../json.js";
import type { LinkedAsset, PreviewRefs, RichTextDoc } from "../types.js";
import { pageHref, sanitizeUrl, telHref } from "../url.js";
import { normalizeDoc } from "./normalize.js";

/** A leaf's resolved form in `refs`, looked up by its identifier. */
export function refLeaf(refs: PreviewRefs, id: unknown): JsonObject | undefined {
  const key = idKey(id);
  const leaf = key === undefined ? undefined : own(own(refs, "leaves"), key);
  return isObject(leaf) ? leaf : undefined;
}

/**
 * The resolved form of a leaf that a `full` relation refers to: its full form in `refs.full`, or
 * its first-level form when `refs` has no full one (a relation inside a referenced leaf).
 */
export function refFullLeaf(refs: PreviewRefs, id: unknown): JsonObject | undefined {
  const key = idKey(id);
  const leaf = key === undefined ? undefined : own(own(refs, "full"), key);
  return isObject(leaf) ? leaf : refLeaf(refs, id);
}

/** An asset's resolved form in `refs`, looked up by its identifier. */
export function refAsset(refs: PreviewRefs, id: unknown): JsonObject | undefined {
  const key = idKey(id);
  const asset = key === undefined ? undefined : own(own(refs, "assets"), key);
  return isObject(asset) ? asset : undefined;
}

/** Only the fields of the download label cross into a link or its rendered mark. */
export function linkedAsset(value: unknown): LinkedAsset | undefined {
  const id = string(own(value, "id"));
  const filename = string(own(value, "filename"));
  const mediaType = string(own(value, "media_type"));
  const size = own(value, "size");
  const title = string(own(value, "title"));
  if (
    id === undefined ||
    filename === undefined ||
    mediaType === undefined ||
    typeof size !== "number" ||
    title === undefined
  )
    return undefined;
  return { id, filename, media_type: mediaType, size, title };
}

export function assetLink(
  refs: PreviewRefs,
  id: unknown,
): { href: string; asset: LinkedAsset } | undefined {
  const target = refAsset(refs, id);
  const url = string(own(target, "url"));
  const href = url === undefined ? null : sanitizeUrl(url, "link");
  const asset = linkedAsset(target);
  return href === null || asset === undefined ? undefined : { href, asset };
}

/** `width/height`, two whole numbers from 1 to 10,000 without leading zeros. */
function isAspectRatio(text: string): boolean {
  const match = /^([1-9]\d*)\/([1-9]\d*)$/.exec(text);
  return match !== null && Number(match[1]) <= 10_000 && Number(match[2]) <= 10_000;
}

/**
 * The props of a stored embed, of a field or of an embed node: its read form with the poster from
 * `refs`, as the server maps it.
 */
export function embedValue(refs: PreviewRefs, value: unknown): JsonObject | undefined {
  if (!isObject(value)) return undefined;
  const text = (key: string) => string(own(value, key));
  const count = (key: string): number | null => {
    const number = own(value, key);
    return typeof number === "number" &&
      Number.isInteger(number) &&
      number >= 0 &&
      number <= 4_294_967_295
      ? number
      : null;
  };
  const provider = text("provider");
  const id = nonEmpty(text("id"));
  const url = nonEmpty(text("url"));
  if ((provider !== "youtube" && provider !== "vimeo") || id === undefined || url === undefined) {
    return undefined;
  }
  const ratio = text("aspect_ratio");
  const status = text("status");
  const poster = own(value, "poster");
  return {
    provider,
    id,
    url,
    start: count("start"),
    hash: nonEmpty(text("hash")) ?? null,
    title: text("title") ?? "",
    caption: nonEmpty(text("caption")) ?? null,
    aspect_ratio: ratio !== undefined && isAspectRatio(ratio) ? ratio : "16/9",
    duration: count("duration"),
    poster: isObject(poster) ? (refAsset(refs, own(poster, "asset")) ?? null) : null,
    status: status === "ok" || status === "unavailable" ? status : "pending",
  };
}

function link(refs: PreviewRefs, attrs: unknown): JsonObject | undefined {
  if (!isObject(attrs)) return undefined;
  const text = (key: string) => string(own(attrs, key));
  let href: string | null | undefined;
  let leaf: unknown = null;
  let newTab = false;
  switch (text("type")) {
    case "page": {
      const target = refLeaf(refs, text("leaf"));
      href = pageHref(string(own(target, "href")), own(attrs, "suffix"));
      leaf = own(target, "id");
      newTab = own(attrs, "new_tab") === true;
      break;
    }
    case "asset": {
      const target = assetLink(refs, text("asset"));
      return target === undefined
        ? undefined
        : { ...target, leaf: null, new_tab: own(attrs, "new_tab") === true };
    }
    case "url": {
      const url = text("url");
      href = url === undefined ? undefined : sanitizeUrl(url, "link");
      newTab = own(attrs, "new_tab") === true;
      break;
    }
    case "email": {
      const email = text("email");
      href = email === undefined ? undefined : sanitizeUrl(`mailto:${email}`, "link");
      break;
    }
    case "phone": {
      const phone = text("phone");
      href = phone === undefined ? undefined : sanitizeUrl(telHref(phone), "link");
      break;
    }
    default:
      return undefined;
  }
  if (typeof href !== "string") return undefined;
  return { href, leaf, new_tab: newTab };
}

/**
 * Resolves a stored rich text value with the given references, as the server does: known nodes,
 * marks and attributes only, page and asset links, images and the posters of videos looked up in
 * `refs`. A link that does not resolve loses its mark and keeps its text; an image that does not
 * resolve to an image asset is dropped, and so is an embed that names no video. A value that is
 * not a document gives null. It never throws.
 */
export function resolveRichText(stored: unknown, refs: PreviewRefs): RichTextDoc | null {
  const doc = normalizeDoc(stored, {
    link: (attrs) => link(refs, attrs),
    image: (attrs) => {
      const asset = refAsset(refs, own(attrs, "asset"));
      return own(asset, "kind") === "image" ? asset : undefined;
    },
    embed: (attrs) => embedValue(refs, attrs),
  });
  return (doc as RichTextDoc | undefined) ?? null;
}

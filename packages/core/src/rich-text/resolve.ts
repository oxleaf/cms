import { idKey, isObject, own, string, type JsonObject } from "../json.js";
import type { PreviewRefs, RichTextDoc } from "../types.js";
import { sanitizeUrl, telHref } from "../url.js";
import { normalizeDoc } from "./normalize.js";

/** A leaf's resolved form in `refs`, looked up by its identifier. */
export function refLeaf(refs: PreviewRefs, id: unknown): JsonObject | undefined {
  const key = idKey(id);
  const leaf = key === undefined ? undefined : own(own(refs, "leaves"), key);
  return isObject(leaf) ? leaf : undefined;
}

/** An asset's resolved form in `refs`, looked up by its identifier. */
export function refAsset(refs: PreviewRefs, id: unknown): JsonObject | undefined {
  const key = idKey(id);
  const asset = key === undefined ? undefined : own(own(refs, "assets"), key);
  return isObject(asset) ? asset : undefined;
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
      href = string(own(target, "href"));
      leaf = own(target, "id");
      break;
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
 * marks and attributes only, links of type `page` and images looked up in `refs`. A link that does
 * not resolve loses its mark and keeps its text; an image that does not resolve to an image asset
 * is dropped. A value that is not a document gives null. It never throws.
 */
export function resolveRichText(stored: unknown, refs: PreviewRefs): RichTextDoc | null {
  const doc = normalizeDoc(stored, {
    link: (attrs) => link(refs, attrs),
    image: (attrs) => {
      const asset = refAsset(refs, own(attrs, "asset"));
      return own(asset, "kind") === "image" ? asset : undefined;
    },
  });
  return (doc as RichTextDoc | undefined) ?? null;
}

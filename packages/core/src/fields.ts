import { deriveSeo } from "./head.js";
import { define, isObject, own, string, uidText, type JsonObject } from "./json.js";
import { assetLink, refAsset, refFullLeaf, refLeaf, resolveRichText } from "./rich-text/resolve.js";
import type {
  FieldPlan,
  LeafData,
  LeafProps,
  PreviewProps,
  PreviewRefs,
  PropsPlan,
} from "./types.js";
import { pageHref, sanitizeUrl, telHref, validSuffix } from "./url.js";

function elements(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function nonEmpty(value: unknown): string | undefined {
  const text = string(value);
  return text === undefined || text === "" ? undefined : text;
}

/** `width/height`, two whole numbers from 1 to 10,000 without leading zeros. */
function isAspectRatio(text: string): boolean {
  const match = /^([1-9]\d*)\/([1-9]\d*)$/.exec(text);
  return match !== null && Number(match[1]) <= 10_000 && Number(match[2]) <= 10_000;
}

class Mapper {
  constructor(
    private readonly plan: PropsPlan,
    private readonly refs: PreviewRefs,
  ) {}

  map(plans: readonly FieldPlan[], fields: unknown): JsonObject {
    const mapped: JsonObject = {};
    for (const field of plans)
      define(mapped, field.handle, this.value(field, own(fields, field.handle)));
    return mapped;
  }

  private value(field: FieldPlan, stored: unknown): unknown {
    const value = stored === null ? undefined : stored;
    switch (field.type) {
      case "text":
      case "number":
      case "boolean":
      case "date-time":
      case "email":
      case "select":
        return value ?? null;
      case "multi-select":
        return value ?? [];
      case "relation": {
        const leaf = field.full === true ? refFullLeaf : refLeaf;
        if (field.multiple === true) {
          return elements(value).flatMap((id) => leaf(this.refs, id) ?? []);
        }
        return leaf(this.refs, value) ?? null;
      }
      case "asset":
        if (field.multiple === true) {
          return elements(value).flatMap((id) => refAsset(this.refs, id) ?? []);
        }
        return refAsset(this.refs, value) ?? null;
      case "link":
        return this.link(value) ?? null;
      case "embed":
        return this.embed(value) ?? null;
      case "rich-text":
        return value === undefined ? null : resolveRichText(value, this.refs);
      case "blocks":
        return elements(value).flatMap((block) => this.block(field, block) ?? []);
      case "struct":
        return this.map(this.structPlan(field), isObject(value) ? value : {});
      case "list":
        return elements(value).flatMap((item) => {
          const uid = uidText(own(item, "_uid"));
          if (uid === undefined) return [];
          return [{ _uid: uid, ...this.map(this.structPlan(field), item) }];
        });
      default:
        return null;
    }
  }

  private structPlan(field: FieldPlan): readonly FieldPlan[] {
    const plans = field.of === undefined ? undefined : own(this.plan.structs, field.of);
    return Array.isArray(plans) ? (plans as FieldPlan[]) : [];
  }

  private block(field: FieldPlan, block: unknown): JsonObject | undefined {
    const uid = uidText(own(block, "_uid"));
    const type = string(own(block, "_type"));
    if (uid === undefined || type === undefined) return undefined;
    if (!Array.isArray(field.allow) || !field.allow.includes(type)) return undefined;
    const plans = own(this.plan.blocks, type);
    if (!Array.isArray(plans)) return undefined;
    return { _uid: uid, _type: type, ...this.map(plans as FieldPlan[], block) };
  }

  /** An embed's props: its read form with the poster from `refs`, as `map_fields` maps it. */
  private embed(value: unknown): JsonObject | undefined {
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
      poster: isObject(poster) ? (refAsset(this.refs, own(poster, "asset")) ?? null) : null,
      status: status === "ok" || status === "unavailable" ? status : "pending",
    };
  }

  private link(value: unknown): JsonObject | undefined {
    if (!isObject(value)) return undefined;
    const text = nonEmpty(value["text"]) ?? null;
    const newTab = typeof value["new_tab"] === "boolean" ? value["new_tab"] : false;
    switch (own(value, "type")) {
      case "page": {
        const target = refLeaf(this.refs, own(value, "leaf"));
        const href = pageHref(string(own(target, "href")), own(value, "suffix"));
        if (target === undefined || href === undefined) return undefined;
        const leaf = {
          id: target["id"],
          content_type: target["content_type"],
          title: target["title"],
        };
        return { type: "page", href, text, new_tab: newTab, leaf };
      }
      case "asset": {
        const target = assetLink(this.refs, own(value, "asset"));
        return target === undefined
          ? undefined
          : { type: "asset", ...target, text, new_tab: newTab };
      }
      case "url": {
        const url = string(own(value, "url"));
        if (url === undefined) return undefined;
        const href = url.startsWith("#") && validSuffix(url) ? url : sanitizeUrl(url, "web");
        return href === null ? undefined : { type: "url", href, text, new_tab: newTab };
      }
      case "email": {
        const email = nonEmpty(own(value, "email"));
        if (email === undefined) return undefined;
        return { type: "email", href: `mailto:${email}`, text, new_tab: false, email };
      }
      case "phone": {
        const phone = nonEmpty(own(value, "phone"));
        if (phone === undefined) return undefined;
        return { type: "phone", href: telHref(phone), text, new_tab: false, phone };
      }
      default:
        return undefined;
    }
  }
}

/**
 * Maps a document's fields, in the stored shape, to props values: every field of the plan in its
 * order and nothing else. A field without a value is null, or empty for the list-valued types.
 * References are looked up in `refs`; one that `refs` lacks is absent.
 */
export function mapFields(
  plan: PropsPlan,
  fields: Record<string, unknown>,
  refs: PreviewRefs,
): Record<string, unknown> {
  return new Mapper(plan, refs).map(Array.isArray(plan.root) ? plan.root : [], fields);
}

/**
 * The props of a previewed page with the unsaved state of the previewed leaf's form merged in.
 *
 * When the page is the previewed leaf, its fields, title and SEO values are rebuilt from the form;
 * when the previewed leaf is shown through a layout leaf, that layout entry is. Everything else is
 * carried over by reference, and neither argument is changed. Props that are not being previewed
 * with a plan, or that do not show the previewed leaf, are returned as they are.
 */
export function applyPreviewUpdate(base: LeafProps, update: PreviewProps): LeafProps {
  const preview = base.preview;
  if (preview === null || preview === undefined || !isObject(preview.plan)) return base;
  const plan = preview.plan;
  const fields = isObject(update.fields) ? update.fields : {};
  const mapped = mapFields(plan, fields, update.refs);
  const titleOf = (current: string): string => {
    const title = plan.title_field === null ? undefined : string(own(fields, plan.title_field));
    return title ?? current;
  };

  if (base.leaf?.id === preview.leaf_id) {
    const title = titleOf(base.leaf.title);
    const seo = plan.seo_field === null ? null : own(mapped, plan.seo_field);
    return {
      ...base,
      leaf: { ...base.leaf, title },
      fields: mapped as unknown as LeafProps["fields"],
      seo: deriveSeo({
        title,
        canonical: base.seo.canonical,
        preview: true,
        seo: isObject(seo) ? seo : null,
        og_image_transform: preview.og_image_transform,
      }),
    };
  }

  let matched = false;
  const layout: Record<string, LeafData | null> = {};
  for (const [key, entry] of Object.entries(base.layout ?? {})) {
    if (entry !== null && entry.leaf?.id === preview.leaf_id) {
      matched = true;
      define(layout, key, {
        leaf: { ...entry.leaf, title: titleOf(entry.leaf.title) },
        fields: mapped,
      });
    } else {
      define(layout, key, entry);
    }
  }
  return matched ? { ...base, layout } : base;
}

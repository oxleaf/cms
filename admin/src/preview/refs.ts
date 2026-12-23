// The references of a document: the leaf and asset identifiers it names, found by walking it with
// the schema description.

import {
  blockOf,
  contentTypeOf,
  groupOf,
  stringOption,
  type FieldDescription,
  type SchemaDescription,
} from "../data/schema";
import type { Fields } from "../form/types";
import { richTextReferences } from "../form/validation/richtext";

/**
 * The leaf and asset identifiers a document names, each once, in document order. `full` holds the
 * leaves of relation fields declared `full`, which the preview needs in their full form; they are
 * in `leaves` as well.
 */
export interface References {
  leaves: string[];
  assets: string[];
  full: string[];
}

function add(list: string[], id: unknown): void {
  if (typeof id === "string" && id !== "" && !list.includes(id)) list.push(id);
}

function ids(value: unknown): unknown[] {
  return Array.isArray(value) ? (value as unknown[]) : [value];
}

/**
 * The references of `fields`, a document of `contentType`: relation and asset fields, links of
 * type `page` or `asset`, embed posters, and links, images and videos inside rich text, in blocks,
 * structs and lists at any depth.
 */
export function extractReferences(
  fields: Fields,
  schema: SchemaDescription,
  contentType: string,
): References {
  const leaves: string[] = [];
  const assets: string[] = [];
  const full: string[] = [];

  const visit = (descriptions: readonly FieldDescription[], object: unknown) => {
    if (typeof object !== "object" || object === null || Array.isArray(object)) return;
    const record = object as Record<string, unknown>;
    for (const field of descriptions) {
      const value = record[field.handle];
      switch (field.type) {
        case "relation":
          for (const id of ids(value)) {
            add(leaves, id);
            if (field.options["full"] === true) add(full, id);
          }
          break;
        case "asset":
          for (const id of ids(value)) add(assets, id);
          break;
        case "link": {
          const link = value as
            { type?: unknown; leaf?: unknown; asset?: unknown } | null | undefined;
          if (link?.type === "page") add(leaves, link.leaf);
          if (link?.type === "asset") add(assets, link.asset);
          break;
        }
        case "embed": {
          // The poster as stored, `{ asset, source }`: the shape the props mapper resolves.
          const embed = value as { poster?: { asset?: unknown } | null } | null | undefined;
          add(assets, embed?.poster?.asset);
          break;
        }
        case "rich-text": {
          const found = richTextReferences(value);
          for (const id of found.leaves) add(leaves, id);
          for (const id of found.assets) add(assets, id);
          break;
        }
        case "struct":
          visit(groupOf(schema, stringOption(field, "group"))?.fields ?? [], value);
          break;
        case "list":
          if (Array.isArray(value)) {
            const group = groupOf(schema, stringOption(field, "group"));
            for (const item of value as unknown[]) visit(group?.fields ?? [], item);
          }
          break;
        case "blocks":
          if (Array.isArray(value)) {
            for (const item of value as unknown[]) {
              if (typeof item !== "object" || item === null) continue;
              const type = (item as Record<string, unknown>)["_type"];
              const block = typeof type === "string" ? blockOf(schema, type) : null;
              visit(block?.fields ?? [], item);
            }
          }
          break;
        default:
          break;
      }
    }
  };
  visit(contentTypeOf(schema, contentType)?.fields ?? [], fields);
  return { leaves, assets, full };
}

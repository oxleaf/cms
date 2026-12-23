// The fields a write accepts: a write refuses a key the schema description does not know
// (`validation.unknownField`, content-model.md 5.4) and keeps the stored ones itself, so the save
// leaves such keys out (5.1). They reach the values only from a backup or a copied block made
// before a schema change; the values themselves keep them. The metadata of a video is left out
// too, because the server takes it only from its own resolution.

import {
  blockOf,
  contentTypeOf,
  groupOf,
  stringOption,
  type FieldDescription,
  type SchemaDescription,
} from "../data/schema";
import { mapEmbedNodes, writtenEmbed } from "./embed";
import type { Fields } from "./types";

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** What `mapFields` does with a value that holds no fields of its own, and with unknown keys. */
interface FieldMap {
  value: (field: FieldDescription, value: unknown) => unknown;
  /** Keeps the keys that the schema description does not know. */
  keepUnknown: boolean;
}

/** `object` with its values mapped; its unknown keys but the `reserved` ones may be left out. */
function mapObject(
  schema: SchemaDescription,
  fields: readonly FieldDescription[],
  object: Readonly<Record<string, unknown>>,
  reserved: readonly string[],
  map: FieldMap,
): Readonly<Record<string, unknown>> {
  let changed = false;
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(object)) {
    const field = fields.find((candidate) => candidate.handle === key);
    if (field === undefined && !map.keepUnknown && !reserved.includes(key)) {
      changed = true;
      continue;
    }
    out[key] = field === undefined ? value : mapValue(schema, field, value, map);
    changed ||= out[key] !== value;
  }
  return changed ? out : object;
}

function mapItems(items: readonly unknown[], change: (item: unknown) => unknown): unknown {
  const next = items.map(change);
  return next.every((item, index) => item === items[index]) ? items : next;
}

/** The value of one field with everything in its structs, blocks and list items mapped. */
function mapValue(
  schema: SchemaDescription,
  field: FieldDescription,
  value: unknown,
  map: FieldMap,
): unknown {
  switch (field.type) {
    case "struct": {
      const group = groupOf(schema, stringOption(field, "group"));
      return isObject(value) && group !== null
        ? mapObject(schema, group.fields, value, [], map)
        : value;
    }
    case "blocks":
      if (!Array.isArray(value)) return value;
      return mapItems(value, (item) => {
        if (!isObject(item) || typeof item["_type"] !== "string") return item;
        // A block type the description does not know is refused as a whole by the write.
        const block = blockOf(schema, item["_type"]);
        return block === null
          ? item
          : mapObject(schema, block.fields, item, ["_uid", "_type"], map);
      });
    case "list": {
      const group = groupOf(schema, stringOption(field, "group"));
      if (!Array.isArray(value) || group === null) return value;
      return mapItems(value, (item) =>
        isObject(item) ? mapObject(schema, group.fields, item, ["_uid"], map) : item,
      );
    }
    default:
      return map.value(field, value);
  }
}

/**
 * The fields of a document of `contentType` with every value mapped, at any depth of structs,
 * blocks and lists. What does not change keeps its identity.
 */
export function mapFields(
  schema: SchemaDescription,
  contentType: string,
  fields: Fields,
  value: FieldMap["value"],
  keepUnknown = true,
): Fields {
  const type = contentTypeOf(schema, contentType);
  if (type === null) return fields;
  return mapObject(schema, type.fields, fields, [], { value, keepUnknown });
}

/** The embed of an embed field, or every one in a rich text, changed. */
export function mapEmbeds(
  field: FieldDescription,
  value: unknown,
  change: (embed: unknown) => unknown,
): unknown {
  if (field.type === "embed") return change(value);
  return field.type === "rich-text" ? mapEmbedNodes(value, change) : value;
}

function writtenValue(field: FieldDescription, value: unknown): unknown {
  return mapEmbeds(field, value, writtenEmbed);
}

/**
 * The fields of a document of `contentType` as a write accepts them: without unknown keys, which
 * `keepUnknown` leaves in, and each embed without the metadata that the server adds.
 */
export function writtenFields(
  schema: SchemaDescription,
  contentType: string,
  fields: Fields,
  keepUnknown = false,
): Fields {
  return mapFields(schema, contentType, fields, writtenValue, keepUnknown);
}

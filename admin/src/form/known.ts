// The fields a write accepts: a write refuses a key the schema description does not know
// (`validation.unknownField`, content-model.md 5.4) and keeps the stored ones itself, so the save
// leaves such keys out (5.1). They reach the values only from a backup or a copied block made
// before a schema change; the values themselves keep them.

import {
  blockOf,
  contentTypeOf,
  groupOf,
  stringOption,
  type FieldDescription,
  type SchemaDescription,
} from "../data/schema";
import type { Fields } from "./types";

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** `fields` without the keys of `object` that are neither one of them nor `reserved`. */
function knownKeys(
  schema: SchemaDescription,
  fields: readonly FieldDescription[],
  object: Readonly<Record<string, unknown>>,
  reserved: readonly string[],
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(object)) {
    const field = fields.find((candidate) => candidate.handle === key);
    if (field !== undefined) out[key] = knownValue(schema, field, value);
    else if (reserved.includes(key)) out[key] = value;
  }
  return out;
}

/** The value of one field with the unknown keys of its structs, blocks and list items left out. */
function knownValue(schema: SchemaDescription, field: FieldDescription, value: unknown): unknown {
  switch (field.type) {
    case "struct": {
      const group = groupOf(schema, stringOption(field, "group"));
      return isObject(value) && group !== null ? knownKeys(schema, group.fields, value, []) : value;
    }
    case "blocks":
      return Array.isArray(value)
        ? value.map((item: unknown) => {
            if (!isObject(item) || typeof item["_type"] !== "string") return item;
            // A block type the description does not know is refused as a whole by the write.
            const block = blockOf(schema, item["_type"]);
            return block === null ? item : knownKeys(schema, block.fields, item, ["_uid", "_type"]);
          })
        : value;
    case "list": {
      const group = groupOf(schema, stringOption(field, "group"));
      return Array.isArray(value) && group !== null
        ? value.map((item: unknown) =>
            isObject(item) ? knownKeys(schema, group.fields, item, ["_uid"]) : item,
          )
        : value;
    }
    default:
      return value;
  }
}

/** The fields of a document of `contentType` as a write accepts them. */
export function knownFields(
  schema: SchemaDescription,
  contentType: string,
  fields: Fields,
): Fields {
  const type = contentTypeOf(schema, contentType);
  return type === null ? fields : knownKeys(schema, type.fields, fields, []);
}

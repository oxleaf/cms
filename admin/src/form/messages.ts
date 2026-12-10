// The arguments of a validation message: what the server and the validator send, and what the
// client adds from the schema description.

import { blockOf, type SchemaDescription } from "../data/schema";
import { currentLanguage, pickLabel, t } from "../i18n";

/**
 * The arguments of a problem's message as the translation function takes them (`null` becomes an
 * empty string), with what the client adds: `blocks.min` names the allowed block type's plural
 * label as `plural`, or the text of `blocks.plural` when the field allows several types.
 */
export function messageArgs(
  key: string,
  args: Readonly<Record<string, unknown>>,
  schema: SchemaDescription | null,
): Record<string, string | number> {
  const out: Record<string, string | number> = {};
  for (const [name, value] of Object.entries(args)) {
    if (typeof value === "string" || typeof value === "number") out[name] = value;
    else if (value === null || value === undefined) out[name] = "";
  }
  if (key === "blocks.min" && out["plural"] === undefined) {
    const handle = args["block"];
    const block = typeof handle === "string" && schema !== null ? blockOf(schema, handle) : null;
    out["plural"] =
      block === null ? t("blocks.plural") : pickLabel(block.label_plural, currentLanguage());
  }
  return out;
}

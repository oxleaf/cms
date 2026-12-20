// The field registry: exactly one component per field type, fixed at build time. Nothing adds,
// replaces or wraps an entry; `<Field>` is its only caller.

import type { ComponentType } from "react";
import type { ENUMS } from "../data/contract.gen";
import type { FieldDescription } from "../data/schema";
import { AssetField } from "./fields/AssetField";
import { BlocksField } from "./fields/BlocksField";
import { BooleanField } from "./fields/BooleanField";
import { DateTimeField } from "./fields/DateTimeField";
import { EmailField } from "./fields/EmailField";
import { LinkField } from "./fields/LinkField";
import { ListField } from "./fields/ListField";
import { MultiSelectField } from "./fields/MultiSelectField";
import { NumberField } from "./fields/NumberField";
import { RelationField } from "./fields/RelationField";
import { RichTextField } from "./fields/RichTextField";
import { SelectField } from "./fields/SelectField";
import { StructField } from "./fields/StructField";
import { TextField } from "./fields/TextField";
import { UnsupportedField } from "./fields/UnsupportedField";
import type { FieldPath } from "./types";

/** The field types of the schema description. */
export type FieldType = (typeof ENUMS.field_type)[number];

export interface FieldProps {
  /** This field's entry in the schema description. */
  field: FieldDescription;
  /** TanStack Form's name of the value: "fields.title", "fields.blocks[2].heading". */
  name: string;
  /** The stable path of the value. */
  path: FieldPath;
  /** DOM id of the control; "<id>-label", "<id>-help", "<id>-count" and "<id>-error" derive from it. */
  id: string;
  /** The user may not change this value. */
  disabled: boolean;
  /** No edit right on this site; a shared field for a translator. */
  disabledReason: "site" | "shared" | null;
}

export type FieldComponent = ComponentType<FieldProps>;

export const fieldRegistry: Readonly<Record<FieldType, FieldComponent>> = Object.freeze({
  text: TextField,
  "rich-text": RichTextField,
  number: NumberField,
  boolean: BooleanField,
  "date-time": DateTimeField,
  email: EmailField,
  select: SelectField,
  "multi-select": MultiSelectField,
  relation: RelationField,
  asset: AssetField,
  link: LinkField,
  // The embed editor comes with part 4 of the video embeds; until then the value stays untouched.
  embed: UnsupportedField,
  blocks: BlocksField,
  struct: StructField,
  list: ListField,
});

// A form field of a description as a field description of the schema's JSON shape, so it renders
// through `<Field>` and the field registry. Its labels, help and option labels are the resolved
// texts; a description names a field type, never a component.

import type { FieldDescription, GroupDescription, SchemaDescription } from "../data/schema";
import type { SessionData } from "../data/session";
import { LINK_TYPES } from "../form/validation/link";
import { t, tEnum, type EnumFamily } from "../i18n";
import { memberAt, str } from "./refs";
import { siteName, textOf, type TextScope } from "./texts";
import type { FormFieldJson, OptionsJson } from "./types";
import { assignmentsOf } from "./widgets/RoleAssignments";

/** One option of a select: its value and its text. */
export interface OptionItem {
  value: string;
  label: string;
}

/** The options of an option source. */
export function optionItems(
  options: OptionsJson | null,
  context: {
    scope: TextScope;
    session: SessionData | null;
    schema: SchemaDescription | null;
    /** The items a loader read for this key or input. */
    loaded: unknown;
    /** The labels of the registered extensions' audit codes. */
    auditCodes: Readonly<Record<string, { text: string } | { key: string }>>;
  },
): OptionItem[] {
  if (options === null) return [];
  if ("fixed" in options) {
    return options.fixed.map(([value, text]) => ({ value, label: textOf(text, context.scope) }));
  }
  if ("enum" in options) {
    return options.values.map((value) => ({
      value: str(value),
      label: tEnum(options.enum as EnumFamily, str(value)),
    }));
  }
  if ("sites" in options) {
    return (context.session?.access.sites ?? []).map((access) => {
      const group = context.schema?.site_groups.find((entry) => entry.handle === access.site_group);
      return {
        value: access.site,
        label: `${group?.name ?? access.site_group} – ${siteName(context.schema, access.site)}`,
      };
    });
  }
  if ("site_groups" in options) {
    return (context.schema?.site_groups ?? []).map((group) => ({
      value: group.handle,
      label: group.name,
    }));
  }
  if ("audit_codes" in options) {
    // The core codes, then the extensions' in registration order, as the server lists them.
    return [
      { value: "", label: t("audit.allActions") },
      ...options.audit_codes.map((code) => {
        const own = context.auditCodes[code];
        return {
          value: code,
          label: own === undefined ? tEnum("audit.action", code) : textOf(own),
        };
      }),
    ];
  }
  const items = memberAt(context.loaded, "items");
  if (!Array.isArray(items)) return [];
  return items.flatMap((item: unknown) => {
    const value = memberAt(item, options.read.value);
    const label = memberAt(item, options.read.label);
    return value === null
      ? []
      : [{ value: str(value), label: label === null ? str(value) : str(label) }];
  });
}

/** The prefix of the groups a resource form adds for its struct and list fields. */
const GROUP_PREFIX = "__resource.";

/** The field descriptions and groups of a resource form's fields, without its widgets. */
export function describeFields(
  fields: readonly FormFieldJson[],
  context: Parameters<typeof optionItems>[1] & { loadedOptions: unknown },
  prefix = "",
): { fields: FieldDescription[]; groups: GroupDescription[] } {
  const out: FieldDescription[] = [];
  const groups: GroupDescription[] = [];
  for (const field of fields) {
    if (field.type === "widget") continue;
    const label = { en: textOf(field.label, context.scope) };
    const options: Record<string, unknown> = {};
    const limits = field.limits;
    switch (field.type) {
      case "text":
        options["max"] = limits?.max_length ?? null;
        options["multiline"] = false;
        break;
      case "number":
        options["integer"] = limits?.integer ?? false;
        options["min"] = limits?.min ?? null;
        options["max"] = limits?.max ?? null;
        options["nullable"] = !field.required;
        break;
      case "select":
      case "multi-select": {
        const items = optionItems(field.options, {
          ...context,
          loaded: memberAt(context.loadedOptions, field.input),
        });
        options["options"] = items.map((item) => ({
          value: item.value,
          label: { en: item.label },
        }));
        options["nullable"] = !field.required;
        options["min"] = limits?.min_count ?? null;
        options["max"] = limits?.max_count ?? null;
        break;
      }
      case "relation":
        options["to"] = field.relation ?? [];
        options["multiple"] = false;
        options["min"] = limits?.min_count ?? null;
        options["max"] = limits?.max_count ?? null;
        break;
      case "asset":
        options["accept"] = [];
        options["multiple"] = false;
        options["min"] = null;
        options["max"] = null;
        break;
      case "link":
        options["link_types"] = field.link_types ?? LINK_TYPES;
        options["url_accepts_path"] = field.url_accepts_path;
        options["with_text"] = false;
        break;
      case "date-time":
        options["precision"] = "date-time";
        break;
      case "struct":
      case "list": {
        const handle = `${GROUP_PREFIX}${prefix}${field.input}`;
        const inner = describeFields(field.items, context, `${prefix}${field.input}.`);
        groups.push({ handle, label, fields: inner.fields }, ...inner.groups);
        options["group"] = handle;
        if (field.type === "list") {
          options["min"] = limits?.min_count ?? null;
          options["max"] = limits?.max_count ?? null;
        }
        break;
      }
      default:
        break;
    }
    out.push({
      handle: field.input,
      type: field.type,
      label,
      help: field.help === null ? null : { en: textOf(field.help, context.scope) },
      required: field.required,
      shared: false,
      indexed: false,
      implicit: false,
      tab: null,
      width: "full",
      default: field.default ?? null,
      options,
    });
  }
  return { fields: out, groups };
}

/** The empty value of a field type. */
function blank(field: FormFieldJson): unknown {
  switch (field.type) {
    case "text":
    case "email":
      return "";
    case "boolean":
      return false;
    case "multi-select":
    case "list":
      return [];
    case "widget":
      return field.widget === "scope_matrix" ? {} : [];
    default:
      return null;
  }
}

/** The members of a link that name its target, by link type. */
const LINK_TARGETS: Readonly<Record<string, string | undefined>> = {
  page: "leaf",
  asset: "asset",
  url: "url",
  email: "email",
  phone: "phone",
};

/**
 * A resource's link value as the link field holds it: an action takes and returns the target
 * alone (`{ "leaf": id }`, `{ "url": "/contact" }`), the field holds a link of that type.
 */
function linkOf(value: unknown): unknown {
  if (typeof value !== "object" || value === null || "type" in value) return value;
  for (const [type, member = ""] of Object.entries(LINK_TARGETS)) {
    const target = (value as Record<string, unknown>)[member];
    if (typeof target === "string") {
      return type === "url" ? { type, url: target, new_tab: false } : { type, [member]: target };
    }
  }
  return null;
}

/** The target of a link the field holds, as the action takes it. */
function targetOf(value: unknown): unknown {
  if (typeof value !== "object" || value === null) return value;
  const link = value as Record<string, unknown>;
  const member = LINK_TARGETS[String(link["type"])];
  return member === undefined ? value : { [member]: link[member] ?? null };
}

/** Whether a select field stores numbers: its default is one. */
export function numericSelect(field: FormFieldJson): boolean {
  return field.type === "select" && typeof field.default === "number";
}

/** The first values of a form: the defaults of a create form, the record's members for an update. */
export function initialValues(
  fields: readonly FormFieldJson[],
  record: unknown,
): Record<string, unknown> {
  const values: Record<string, unknown> = {};
  for (const field of fields) {
    let value =
      record === null || record === undefined
        ? (field.default ?? blank(field))
        : (memberAt(record, field.prefill) ?? blank(field));
    if (numericSelect(field) && typeof value === "number") value = String(value);
    if (field.type === "link") value = linkOf(value);
    values[field.input] = value;
  }
  return values;
}

/** The action's input of a form's values: numbers for numeric selects, dotted inputs nested. */
export function inputOf(
  fields: readonly FormFieldJson[],
  values: Readonly<Record<string, unknown>>,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const field of fields) {
    let value = values[field.input];
    if (numericSelect(field) && typeof value === "string" && value !== "") value = Number(value);
    if (field.widget === "role_assignments") value = assignmentsOf(value);
    if (field.type === "link") value = targetOf(value);
    const path = field.input.split(".");
    let target = out;
    for (const key of path.slice(0, -1)) {
      const next = target[key];
      target[key] = typeof next === "object" && next !== null ? next : {};
      target = target[key] as Record<string, unknown>;
    }
    target[path[path.length - 1] ?? field.input] = value;
  }
  return out;
}

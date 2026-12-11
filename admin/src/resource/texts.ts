// The texts of a description: catalogue keys with their arguments, and extension texts that the
// server already resolved to the user's language, formatted as ICU messages. Every text is plain
// text; nothing is parsed as HTML or Markdown.

import { IntlMessageFormat } from "intl-messageformat";
import type { SchemaDescription } from "../data/schema";
import type { SessionData } from "../data/session";
import { currentLanguage, hasKey, pickLabel, t, tEnum, type EnumFamily } from "../i18n";
import { resolveRef, str, type RefScope } from "./refs";
import type { ResourceDescription, ResourceJson, TextArgJson, TextJson } from "./types";

/** What texts resolve against. */
export interface TextScope extends RefScope {
  resource?: ResourceJson | null;
  schema?: SchemaDescription | null;
}

const formats = new Map<string, IntlMessageFormat>();

function formatText(source: string, args: Record<string, string | number>): string {
  const language = currentLanguage();
  const cacheKey = `${language}\u0000${source}`;
  let format = formats.get(cacheKey);
  try {
    if (format === undefined) {
      format = new IntlMessageFormat(source, language === "nl" ? "nl-NL" : "en-GB");
      formats.set(cacheKey, format);
    }
    return String(format.format(args));
  } catch {
    return source;
  }
}

/** A site's name from the schema description; the handle when the schema does not know it. */
export function siteName(schema: SchemaDescription | null | undefined, handle: string): string {
  for (const group of schema?.site_groups ?? []) {
    for (const site of group.sites) if (site.handle === handle) return site.name;
  }
  return handle;
}

/** A site group's name from the schema description; the handle when the schema does not know it. */
export function groupName(schema: SchemaDescription | null | undefined, handle: string): string {
  return schema?.site_groups.find((group) => group.handle === handle)?.name ?? handle;
}

function argValue(arg: TextArgJson, scope: TextScope): string | number {
  if ("singular" in arg) {
    return scope.resource === undefined || scope.resource === null
      ? ""
      : textOf(scope.resource.singular, { ...scope, resource: null });
  }
  if ("label" in arg) {
    return scope.resource === undefined || scope.resource === null
      ? ""
      : textOf(scope.resource.label, { ...scope, resource: null });
  }
  if ("ctx" in arg && arg.ctx === "site" && typeof scope.site === "string") {
    return siteName(scope.schema, scope.site);
  }
  const value = resolveRef(arg, scope);
  return typeof value === "number" ? value : str(value);
}

/** A text of a description, with its arguments resolved in `scope` and `extra` added. */
export function textOf(
  text: TextJson,
  scope: TextScope = {},
  extra: Readonly<Record<string, string | number>> = {},
): string {
  const args: Record<string, string | number> = {};
  if ("text" in text) {
    // An extension text names the members of its row or record as ICU arguments ("Delete {sku}?").
    for (const source of [scope.record, scope.row]) {
      if (typeof source !== "object" || source === null || Array.isArray(source)) continue;
      for (const [name, value] of Object.entries(source as Record<string, unknown>)) {
        if (typeof value === "string" || typeof value === "number") args[name] = value;
      }
    }
  }
  for (const [name, arg] of Object.entries(text.args ?? {})) args[name] = argValue(arg, scope);
  Object.assign(args, extra);
  if ("key" in text) {
    const key = text.key;
    return hasKey(key) ? t(key, args) : key;
  }
  return formatText(text.text, args);
}

/** The text of a label source for a value; an unknown key shows the key itself. */
export function labelText(
  source: string,
  value: unknown,
  description: ResourceDescription,
  schema: SchemaDescription | null | undefined,
): string {
  if (value === null || value === undefined) return "";
  const text = str(value);
  if (source.startsWith("enum:")) return tEnum(source.slice(5) as EnumFamily, text);
  const extension = (labels: Readonly<Record<string, TextJson>>) => {
    const label = labels[text];
    return label === undefined ? null : textOf(label);
  };
  switch (source) {
    case "content_type": {
      if (text === "asset") return t("trash.typeAsset");
      const type = schema?.schema.content_types?.find((entry) => entry.handle === text);
      return type === undefined ? text : pickLabel(type.label, currentLanguage());
    }
    case "site":
      return siteName(schema, text);
    case "site_group":
      return groupName(schema, text);
    case "capability":
      return extension(description.labels.capabilities) ?? tEnum("capability", text);
    case "audit_code":
      return extension(description.labels.audit_codes) ?? tEnum("audit.action", text);
    case "target_kind":
      return extension(description.labels.target_kinds) ?? tEnum("trash.kind", text);
    default:
      return text;
  }
}

/** The texts of an actor: what it shows, and whether it is an agent token. */
export function actorText(
  actor: unknown,
  description: ResourceDescription,
): { text: string; agent: boolean } {
  if (typeof actor !== "object" || actor === null) return { text: "", agent: false };
  const value = actor as Record<string, unknown>;
  const name = typeof value["name"] === "string" ? value["name"] : "";
  switch (value["kind"]) {
    case "token":
      return {
        text: t("actor.token", {
          token: typeof value["token_name"] === "string" ? value["token_name"] : "",
          owner: name,
        }),
        agent: true,
      };
    case "system":
      return { text: t("actor.system"), agent: false };
    case "extension": {
      const namespace = typeof value["namespace"] === "string" ? value["namespace"] : "";
      const extension = description.extensions.find((entry) => entry.namespace === namespace);
      const label = extension === undefined ? namespace : textOf(extension.label);
      return { text: t("audit.actor.extension", { label }), agent: false };
    }
    default:
      return { text: name, agent: false };
  }
}

/** Whether the signed-in user holds a permission (`leaf:<action>`, `capability:<key>`, `self`), on
 * `site` when one is given, else on any site. */
export function holdsPermission(
  session: SessionData | null,
  permission: string,
  site?: string | null,
): boolean {
  if (permission === "self") return session !== null;
  if (session === null) return false;
  const sites = session.access.sites.filter(
    (entry) => site === undefined || site === null || entry.site === site,
  );
  if (permission.startsWith("leaf:")) {
    const action = permission.slice(5);
    return sites.some((entry) => (entry.leaf_actions as readonly string[]).includes(action));
  }
  if (permission.startsWith("capability:")) {
    const capability = permission.slice(11);
    return (
      session.access.capabilities.includes(capability) ||
      sites.some((entry) => entry.capabilities.includes(capability))
    );
  }
  return false;
}

// A column's value in a table cell or a `fields` section: the column kinds of the vocabulary, and
// the unsupported node for a kind this bundle does not know.

import { clsx } from "clsx";
import { Bot } from "lucide-react";
import type { ReactNode } from "react";
import { useSchema } from "../../data/schema";
import { t } from "../../i18n";
import { formatDate, formatDateTime, formatNumber, wholeDaysUntil } from "../../i18n/format";
import { Avatar } from "../../ui/Avatar";
import { Icon } from "../../ui/Icon";
import { Link } from "../../ui/Link";
import { ToneBadge } from "../../ui/ToneBadge";
import { useDescription, useTimeZone } from "../context";
import { holds, memberAt, str, type RefScope } from "../refs";
import { actorText, labelText, textOf } from "../texts";
import type { ColumnJson, ResourceJson } from "../types";
import { widgets } from "../widgets";

/** The colour of a label's dot (`ColumnJson.dots`), in the status colours. */
const DOTS: Readonly<Record<string, string>> = {
  positive: "text-status-published",
  pending: "text-status-scheduled",
  neutral: "text-muted",
};

/** What the bundle shows for a node it does not know: a text, no request and no import. */
export function UnsupportedNode() {
  return <span data-unsupported="">{t("resource.unsupported")}</span>;
}

/** A template with every `{path}` replaced by the row's member; `null` when one is missing. */
export function fillTemplate(template: string, row: unknown): string | null {
  let out = "";
  let rest = template;
  for (let start = rest.indexOf("{"); start !== -1; start = rest.indexOf("{")) {
    const end = rest.indexOf("}", start);
    if (end === -1) break;
    const value = memberAt(row, rest.slice(start + 1, end));
    if (value === null || value === "") return null;
    out += rest.slice(0, start) + str(value);
    rest = rest.slice(end + 1);
  }
  return out + rest;
}

/** The browser clock, which tests replace. */
export function now(): Date {
  return new Date();
}

/** The path of the screen of an audit target, or `null` when it has none. */
function targetPath(
  target: Record<string, unknown>,
  site: string | null,
  resources: readonly ResourceJson[],
): string | null {
  if (target["state"] !== undefined && target["state"] !== "exists") return null;
  const id = typeof target["id"] === "string" ? target["id"] : null;
  if (id === null) return null;
  switch (target["kind"]) {
    case "leaf":
      return site === null ? null : `/admin/sites/${site}/leaves/${id}`;
    case "asset":
      return `/admin/assets/${id}`;
    case "user":
      return `/admin/users/${id}`;
    case "token": {
      const owner = typeof target["owner"] === "string" ? target["owner"] : null;
      return owner === null ? null : `/admin/users/${owner}`;
    }
    default: {
      const resource = resources.find((entry) => entry.audit_target === target["kind"]);
      return resource?.paths.detail === null || resource === undefined
        ? null
        : `/admin${resource.paths.detail.replace("{id}", encodeURIComponent(id))}`;
    }
  }
}

/** The value of a column for a row. */
export function CellValue({
  column,
  row,
  scope,
  resource,
  detailPath,
}: {
  column: ColumnJson;
  row: unknown;
  scope: RefScope;
  resource: ResourceJson | null;
  /** The detail of the row, for a column that links to it. */
  detailPath?: string | null;
}) {
  const description = useDescription();
  const schema = useSchema();
  const zone = useTimeZone();
  const textScope = { ...scope, row, resource, schema };
  const value = column.member === null ? null : memberAt(row, column.member);
  const nullText = column.null_text === null ? null : textOf(column.null_text, textScope);
  let content: ReactNode;
  const blank = value === null || value === "";
  switch (column.kind) {
    case "text":
      content = blank ? nullText : typeof value === "string" ? value : JSON.stringify(value);
      break;
    case "template":
      content =
        fillTemplate(column.template ?? "", row) ??
        (column.fallback === null ? null : fillTemplate(column.fallback, row)) ??
        nullText;
      break;
    case "number":
      content = typeof value === "number" ? formatNumber(value) : nullText;
      break;
    case "datetime":
      content = typeof value === "string" && !blank ? formatDateTime(value, zone) : nullText;
      break;
    case "date":
      content = typeof value === "string" && !blank ? formatDate(value, zone) : nullText;
      break;
    case "days_until":
      content =
        typeof value === "string" && !blank
          ? t("resource.daysUntil", { n: wholeDaysUntil(value, now()) })
          : nullText;
      break;
    case "badge": {
      const tone = blank ? undefined : column.tones[str(value)];
      content =
        tone === undefined ? null : (
          <ToneBadge tone={tone.tone}>{textOf(tone.text, textScope)}</ToneBadge>
        );
      break;
    }
    case "label": {
      const label = blank ? nullText : labelText(column.source ?? "", value, description, schema);
      const dot = blank ? undefined : DOTS[column.dots[str(value)] ?? ""];
      content =
        dot === undefined ? (
          label
        ) : (
          <span className={clsx("inline-flex items-center gap-1.5", dot)}>
            <span aria-hidden="true" className="size-1.5 shrink-0 rounded-full bg-current" />
            {label}
          </span>
        );
      break;
    }
    case "actor": {
      const actor = actorText(value, description);
      content = actor.agent ? (
        <span className="inline-flex items-center gap-1">
          <Icon icon={Bot} name="agent" />
          {actor.text}
          <span className="text-xs text-muted">{t("resource.agent")}</span>
        </span>
      ) : (
        actor.text
      );
      break;
    }
    case "target": {
      const target =
        typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {};
      const label = typeof target["label"] === "string" ? target["label"] : "";
      const site = column.site_member === null ? null : memberAt(row, column.site_member);
      const path = targetPath(
        target,
        typeof site === "string" ? site : null,
        description.resources,
      );
      content = path === null ? label : <Link to={path}>{label}</Link>;
      break;
    }
    case "widget":
      if (column.widget === "scope_matrix") {
        content = <widgets.scope_matrix.Summary value={value} />;
      } else if (column.widget === "role_assignments") {
        content = <widgets.role_assignments.Summary value={value} roles={scopeRoles(scope)} />;
      } else {
        content = <UnsupportedNode />;
      }
      break;
    default:
      return <UnsupportedNode />;
  }
  if (column.link === "detail" && detailPath !== undefined && detailPath !== null) {
    content = <Link to={detailPath}>{content}</Link>;
  }
  if (column.avatar && typeof value === "string") {
    content = (
      <span className="inline-flex items-center gap-2.5 font-medium">
        <Avatar
          name={value}
          current={typeof scope.user === "string" && memberAt(row, "id") === scope.user}
        />
        {content}
      </span>
    );
  }
  const secondary =
    column.secondary === null || !holds(column.secondary.when, { ...scope, row })
      ? null
      : column.secondary.text === null
        ? fillTemplate(column.secondary.template ?? "", row)
        : textOf(column.secondary.text, textScope);
  const badges = column.badges.filter((badge) => holds(badge.when, { ...scope, row }));
  if (secondary === null && badges.length === 0) return <>{content}</>;
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <span>{content}</span>
      {secondary === null ? null : <span className="text-muted">{secondary}</span>}
      {badges.map((badge, index) => (
        <ToneBadge key={index} tone={badge.tone}>
          {textOf(badge.text, textScope)}
        </ToneBadge>
      ))}
    </span>
  );
}

/** The roles of the screen's data, for the role assignments summary. */
function scopeRoles(scope: RefScope): { handle: string; label: string }[] {
  const items = memberAt(scope.data, "options.roles.items");
  if (!Array.isArray(items)) return [];
  return items.flatMap((item: unknown) => {
    const role = item as { handle?: unknown; label?: unknown } | null;
    return role !== null && typeof role.handle === "string" && typeof role.label === "string"
      ? [{ handle: role.handle, label: role.label }]
      : [];
  });
}

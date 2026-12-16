// `role_assignments`: the role assignments of a user. The editor offers only the roles, scopes and
// panels the signed-in user holds (an administrator, who holds every core capability, is offered
// every role); the server checks every assignment again.

import { useId } from "react";
import type { PanelDescription, SchemaDescription } from "../../data/schema";
import { useSchema } from "../../data/schema";
import { useSession, type SessionData } from "../../data/session";
import { currentLanguage, pickLabel, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Checkbox } from "../../ui/Checkbox";
import { Fieldset } from "../../ui/Fieldset";
import { InlineError } from "../../ui/InlineError";
import { groupName, siteName } from "../texts";

/** One assignment: a role, a scope and the panels it is limited to. */
export interface Assignment {
  role: string;
  scope: { site_group: string } | { site: string };
  panels: "all" | readonly string[];
}

/** A role of `role_list`. */
export interface RoleOption {
  handle: string;
  label: string;
}

/** The core install-wide capabilities: a user who holds every one sees every role. */
const CORE_CAPABILITIES = [
  "assets.view",
  "assets.upload",
  "assets.edit",
  "assets.delete",
  "users.manage",
  "audit.view",
  "tokens.manage_all",
  "trash.empty",
];

/** A role handle as a label, when `role_list` did not give one: "translator" → "Translator". */
function humanizeHandle(handle: string): string {
  const text = handle.replace(/[-_]+/g, " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** The assignments of a value; malformed entries are left out. */
export function assignmentsOf(value: unknown): Assignment[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((entry: unknown) => {
    if (typeof entry !== "object" || entry === null) return [];
    const item = entry as Record<string, unknown>;
    const scope = item["scope"] as Record<string, unknown> | null | undefined;
    if (typeof item["role"] !== "string" || typeof scope !== "object" || scope === null) return [];
    const panels = item["panels"];
    const assignment: Assignment = {
      role: item["role"],
      scope:
        typeof scope["site"] === "string"
          ? { site: scope["site"] }
          : { site_group: typeof scope["site_group"] === "string" ? scope["site_group"] : "" },
      panels: Array.isArray(panels)
        ? panels.filter((panel): panel is string => typeof panel === "string")
        : "all",
    };
    return [assignment];
  });
}

/** The roles of a `role_list` output. */
export function rolesOf(output: unknown): RoleOption[] {
  const items = (output as { items?: unknown } | null)?.items;
  if (!Array.isArray(items)) return [];
  return items.flatMap((item: unknown) => {
    const role = item as { handle?: unknown; label?: unknown } | null;
    return role !== null && typeof role.handle === "string"
      ? [{ handle: role.handle, label: typeof role.label === "string" ? role.label : role.handle }]
      : [];
  });
}

function groupOfScope(schema: SchemaDescription | null, scope: Assignment["scope"]): string {
  if ("site_group" in scope) return scope.site_group;
  for (const group of schema?.site_groups ?? []) {
    if (group.sites.some((site) => site.handle === scope.site)) return group.handle;
  }
  return "";
}

function panelsOfGroup(schema: SchemaDescription | null, group: string): PanelDescription[] {
  const entry = schema?.schema.panels?.find((candidate) => candidate.site_group === group);
  return entry?.sections.flatMap((section) => section.panels) ?? [];
}

function panelName(schema: SchemaDescription | null, group: string, handle: string): string {
  const panel = panelsOfGroup(schema, group).find((candidate) => candidate.handle === handle);
  return panel === undefined ? handle : pickLabel(panel.label, currentLanguage());
}

function scopeText(schema: SchemaDescription | null, scope: Assignment["scope"]): string {
  const group = groupName(schema, groupOfScope(schema, scope));
  return "site" in scope
    ? t("widget.scopes.site", { group, site: siteName(schema, scope.site) })
    : group;
}

/** "Editor · Oxleaf Demo · Panels: News": one line per assignment. */
export function assignmentLines(
  value: unknown,
  schema: SchemaDescription | null,
  roles: readonly RoleOption[],
): string[] {
  return assignmentsOf(value).map((assignment) => {
    const role =
      roles.find((candidate) => candidate.handle === assignment.role)?.label ??
      humanizeHandle(assignment.role);
    const parts = [role, scopeText(schema, assignment.scope)];
    if (assignment.panels !== "all") {
      const group = groupOfScope(schema, assignment.scope);
      parts.push(
        t("widget.roles.panelsLine", {
          panels: assignment.panels.map((panel) => panelName(schema, group, panel)).join(", "),
        }),
      );
    }
    return parts.join(" · ");
  });
}

/** The read-only summary: one line per assignment. */
export function RoleAssignmentsSummary({
  value,
  roles = [],
}: {
  value: unknown;
  roles?: readonly RoleOption[];
}) {
  const schema = useSchema();
  const lines = assignmentLines(value, schema, roles);
  return (
    <span className="flex flex-col">
      {lines.map((line, index) => (
        <span key={index}>{line}</span>
      ))}
    </span>
  );
}

/** The scopes the signed-in user holds: a whole group when they access each of its sites. */
function scopeOptions(
  session: SessionData | null,
  schema: SchemaDescription | null,
): { value: string; label: string; scope: Assignment["scope"] }[] {
  const accessible = new Set(session?.access.sites.map((entry) => entry.site) ?? []);
  const out: { value: string; label: string; scope: Assignment["scope"] }[] = [];
  for (const group of schema?.site_groups ?? []) {
    const sites = group.sites.filter((site) => accessible.has(site.handle));
    if (sites.length === 0) continue;
    if (sites.length === group.sites.length) {
      out.push({
        value: `group:${group.handle}`,
        label: t("widget.roles.group", { group: group.name }),
        scope: { site_group: group.handle },
      });
    }
    for (const site of sites) {
      out.push({
        value: `site:${site.handle}`,
        label: t("widget.scopes.site", { group: group.name, site: site.name }),
        scope: { site: site.handle },
      });
    }
  }
  return out;
}

function scopeValue(scope: Assignment["scope"]): string {
  return "site" in scope ? `site:${scope.site}` : `group:${scope.site_group}`;
}

/** The panels the signed-in user is limited to on a scope, or `null` when every panel is theirs. */
function limitedPanels(
  session: SessionData | null,
  schema: SchemaDescription | null,
  scope: Assignment["scope"],
): readonly string[] | null {
  const group = groupOfScope(schema, scope);
  const all = panelsOfGroup(schema, group).map((panel) => panel.handle);
  const sites =
    session?.access.sites.filter((entry) =>
      "site" in scope ? entry.site === scope.site : entry.site_group === scope.site_group,
    ) ?? [];
  const held = new Set(sites.flatMap((entry) => entry.panels.map((panel) => panel.panel)));
  return all.every((panel) => held.has(panel)) ? null : all.filter((panel) => held.has(panel));
}

/** The roles the signed-in user may offer. */
export function offeredRoles(
  session: SessionData | null,
  roles: readonly RoleOption[],
): RoleOption[] {
  const capabilities = session?.access.capabilities ?? [];
  if (CORE_CAPABILITIES.every((capability) => capabilities.includes(capability))) return [...roles];
  const held = (session?.user as { roles?: readonly string[] } | undefined)?.roles ?? [];
  return roles.filter((role) => held.includes(role.handle));
}

/** A new row: the first role and scope offered, with every panel the user holds there. */
export function emptyRow(
  session: SessionData | null,
  schema: SchemaDescription | null,
  roles: readonly RoleOption[],
): Assignment {
  const scope = scopeOptions(session, schema)[0]?.scope ?? { site_group: "" };
  return {
    role: offeredRoles(session, roles)[0]?.handle ?? "",
    scope,
    panels: limitedPanels(session, schema, scope) ?? "all",
  };
}

/** The problem of a value, once the form was submitted: no row, or a row without a panel. */
export function assignmentsProblem(value: unknown, required: boolean): string | null {
  const rows = assignmentsOf(value);
  if (required && rows.length === 0) return t("users.rolesRequired");
  if (rows.some((row) => row.panels !== "all" && row.panels.length === 0)) {
    return t("users.choosePanel");
  }
  return null;
}

const SELECT =
  "h-8 min-w-48 rounded-md border border-border-strong bg-surface px-2.5 text-base text-text";

/** The editor of role assignments. */
export function RoleAssignmentsEditor({
  label,
  value,
  onChange,
  roles,
  error,
}: {
  label: string;
  value: unknown;
  onChange: (value: Assignment[]) => void;
  roles: readonly RoleOption[];
  error: string | null;
}) {
  const session = useSession();
  const schema = useSchema();
  const base = useId();
  const rows = assignmentsOf(value);
  const offered = offeredRoles(session, roles);
  const scopes = scopeOptions(session, schema);
  const replace = (index: number, row: Assignment) => {
    onChange(rows.map((current, at) => (at === index ? row : current)));
  };
  return (
    <Fieldset legend={label}>
      {rows.map((row, index) => {
        const group = groupOfScope(schema, row.scope);
        const limited = limitedPanels(session, schema, row.scope);
        const panels = panelsOfGroup(schema, group).filter(
          (panel) => limited === null || limited.includes(panel.handle),
        );
        // A select with no matching option would display its first option as the saved value.
        const canEdit =
          offered.some((role) => role.handle === row.role) &&
          scopes.some((option) => option.value === scopeValue(row.scope)) &&
          (row.panels === "all"
            ? limited === null
            : row.panels.every((handle) => panels.some((panel) => panel.handle === handle)));
        if (!canEdit) {
          return <RoleAssignmentsSummary key={index} value={[row]} roles={roles} />;
        }
        const roleId = `${base}-${String(index)}-role`;
        const scopeId = `${base}-${String(index)}-scope`;
        return (
          <div key={index} className="flex flex-wrap items-end gap-3">
            <div className="flex flex-col gap-1">
              <label htmlFor={roleId} className="text-base font-medium">
                {t("roles.singular")}
              </label>
              <select
                id={roleId}
                className={SELECT}
                value={row.role}
                onChange={(event) => {
                  replace(index, { ...row, role: event.target.value });
                }}
              >
                {offered.map((role) => (
                  <option key={role.handle} value={role.handle}>
                    {role.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="flex flex-col gap-1">
              <label htmlFor={scopeId} className="text-base font-medium">
                {t("roles.col.scope")}
              </label>
              <select
                id={scopeId}
                className={SELECT}
                value={scopeValue(row.scope)}
                onChange={(event) => {
                  const scope = scopes.find((option) => option.value === event.target.value);
                  if (scope === undefined) return;
                  replace(index, {
                    ...row,
                    scope: scope.scope,
                    panels: limitedPanels(session, schema, scope.scope) ?? "all",
                  });
                }}
              >
                {scopes.map((scope) => (
                  <option key={scope.value} value={scope.value}>
                    {scope.label}
                  </option>
                ))}
              </select>
            </div>
            <Fieldset legend={t("widget.roles.panels")}>
              <Checkbox
                checked={row.panels === "all"}
                disabled={limited !== null}
                onCheckedChange={(checked) => {
                  replace(index, { ...row, panels: checked ? "all" : [] });
                }}
              >
                {t("users.allPanels")}
              </Checkbox>
              {row.panels === "all"
                ? null
                : panels.map((panel) => {
                    const chosen = row.panels !== "all" && row.panels.includes(panel.handle);
                    return (
                      <Checkbox
                        key={panel.handle}
                        checked={chosen}
                        onCheckedChange={(checked) => {
                          const current = row.panels === "all" ? [] : row.panels;
                          const next = panels
                            .map((candidate) => candidate.handle)
                            .filter((handle) =>
                              handle === panel.handle ? checked : current.includes(handle),
                            );
                          replace(index, { ...row, panels: next });
                        }}
                      >
                        {pickLabel(panel.label, currentLanguage())}
                      </Checkbox>
                    );
                  })}
            </Fieldset>
            <Button
              type="button"
              variant="secondary"
              onClick={() => {
                onChange(rows.filter((_, at) => at !== index));
              }}
            >
              {t("assignments.remove")}
            </Button>
          </div>
        );
      })}
      <div>
        <Button
          type="button"
          variant="secondary"
          onClick={() => {
            onChange([...rows, emptyRow(session, schema, roles)]);
          }}
        >
          {t("widget.roles.add")}
        </Button>
      </div>
      {error === null ? null : <InlineError>{error}</InlineError>}
    </Fieldset>
  );
}

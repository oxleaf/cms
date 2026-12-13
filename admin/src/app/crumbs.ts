// The breadcrumbs of each screen, from its props and the schema description.

import type { ScreenState } from "./adminRouter";
import { pickLabel, t, type Language } from "../i18n";
import { contentTypeOf, panelOf, type SchemaDescription, type SitePlace } from "../data/schema";
import type { Crumb } from "../ui/Breadcrumbs";
import { panelUrl } from "./panelQuery";

/** The breadcrumb prop of `leaf.edit` and `leaf.create`. */
interface LeafBreadcrumb {
  panel: string | null;
  ancestors: readonly { leaf: string; title: string }[];
}

function asBreadcrumb(value: unknown): LeafBreadcrumb {
  const record = (value ?? {}) as Partial<LeafBreadcrumb>;
  return {
    panel: typeof record.panel === "string" ? record.panel : null,
    ancestors: Array.isArray(record.ancestors) ? record.ancestors : [],
  };
}

/** The panel the leaf of the edit screen belongs to. */
export function leafPanel(screen: ScreenState): string | null {
  if (screen.error !== null || screen.view !== "leaf.edit") return null;
  return asBreadcrumb(screen.props["breadcrumb"]).panel;
}

/** The crumbs from the panel down to the leaf's parent: the panel, then each ancestor. */
function leafTrail(
  breadcrumb: LeafBreadcrumb,
  schema: SchemaDescription,
  place: SitePlace,
  language: Language,
): Crumb[] {
  const site = place.site.handle;
  const panel =
    breadcrumb.panel === null ? null : panelOf(schema, place.group.handle, breadcrumb.panel);
  if (panel === null) return [{ label: t("nav.contentRoot") }];
  return [
    { label: pickLabel(panel.label, language), to: panelUrl(site, panel.handle) },
    ...breadcrumb.ancestors.map((ancestor) => ({
      label: ancestor.title === "" ? t("common.untitled") : ancestor.title,
      to: `/admin/sites/${site}/leaves/${ancestor.leaf}`,
    })),
  ];
}

const FIXED: Readonly<Record<string, Parameters<typeof t>[0]>> = {
  assets: "nav.assets",
  users: "nav.users",
  "user.invite": "nav.users",
  audit: "nav.audit",
  account: "nav.account",
  "account.tokens": "nav.tokens",
  redirects: "nav.redirects",
  trash: "nav.trash",
};

/** The crumbs of a folder path, one per segment, each a link to its folder in the library. */
function folderTrail(folder: string): (Crumb & { path: string })[] {
  if (folder === "") return [];
  const segments = folder.split("/");
  return segments.map((segment, index) => {
    const path = segments.slice(0, index + 1).join("/");
    return { label: segment, path, to: `/admin/assets?folder=${encodeURIComponent(path)}` };
  });
}

/** The breadcrumbs of the current screen; none on an error screen. */
export function crumbsFor(
  screen: ScreenState,
  schema: SchemaDescription | null,
  place: SitePlace | null,
  language: Language,
): Crumb[] {
  if (screen.error !== null || screen.screen === null) return [];
  const props = screen.props;
  if (screen.view === "panel.list" || screen.view === "panel.tree") {
    if (schema === null || place === null) return [];
    const panel = panelOf(schema, place.group.handle, screen.params["panel"] ?? "");
    return panel === null ? [] : [{ label: pickLabel(panel.label, language) }];
  }
  if (screen.view === "leaf.edit" || screen.view === "leaf.revisions") {
    if (schema === null || place === null) return [];
    const leaf = (props["leaf"] ?? {}) as { title?: string; leaf?: string };
    const title = leaf.title === undefined || leaf.title === "" ? t("common.untitled") : leaf.title;
    const trail = leafTrail(asBreadcrumb(props["breadcrumb"]), schema, place, language);
    if (screen.view === "leaf.edit") return [...trail, { label: title }];
    return [
      ...trail,
      { label: title, to: `/admin/sites/${place.site.handle}/leaves/${leaf.leaf ?? ""}` },
      { label: t("leaf.history") },
    ];
  }
  if (screen.view === "leaf.create") {
    if (schema === null || place === null) return [];
    const handle = props["content_type"];
    const type = contentTypeOf(schema, typeof handle === "string" ? handle : null);
    const parentProp: unknown = props["parent"];
    const parent =
      typeof parentProp === "object" && parentProp !== null
        ? (parentProp as { leaf?: string; title?: string })
        : null;
    const trail = leafTrail(asBreadcrumb(props["breadcrumb"]), schema, place, language);
    const parentCrumb: Crumb[] =
      parent === null || parent.leaf === undefined
        ? []
        : [
            {
              label:
                parent.title === undefined || parent.title === ""
                  ? t("common.untitled")
                  : parent.title,
              to: `/admin/sites/${place.site.handle}/leaves/${parent.leaf}`,
            },
          ];
    const label = type === null ? "" : pickLabel(type.label, language);
    return [...trail, ...parentCrumb, { label: t("leaf.create.title", { type: label }) }];
  }
  if (screen.screen === "assets") {
    const folder = screen.query["folder"] ?? "";
    if (folder === "") return [{ label: t("nav.assets") }];
    return [{ label: t("nav.assets"), to: "/admin/assets" }, ...folderTrail(folder)];
  }
  if (screen.screen === "asset.detail") {
    const asset = (props["asset"] ?? {}) as { filename?: string; folder?: string };
    const trail = folderTrail(asset.folder ?? "").map((crumb) => ({
      label: crumb.label,
      to: `/admin/assets?folder=${encodeURIComponent(crumb.path)}`,
    }));
    return [
      { label: t("nav.assets"), to: "/admin/assets" },
      ...trail,
      { label: asset.filename ?? "" },
    ];
  }
  // Roles are reached from Users, so their breadcrumbs start there (admin-ux.md 3.4).
  const users: Crumb = { label: t("nav.users"), to: "/admin/users" };
  const record = (member: string, field: string): string => {
    const data = props["data"];
    const value =
      typeof data === "object" && data !== null
        ? (data as Record<string, unknown>)[member]
        : undefined;
    const text =
      typeof value === "object" && value !== null
        ? (value as Record<string, unknown>)[field]
        : undefined;
    return typeof text === "string" ? text : "";
  };
  if (screen.screen === "roles") return [users, { label: t("nav.roles") }];
  if (screen.screen === "role.detail") {
    return [
      users,
      { label: t("nav.roles"), to: "/admin/roles" },
      { label: record("record", "label") },
    ];
  }
  if (screen.screen === "user.detail") return [users, { label: record("record", "name") }];
  const fixed = FIXED[screen.screen];
  return fixed === undefined ? [] : [{ label: t(fixed) }];
}

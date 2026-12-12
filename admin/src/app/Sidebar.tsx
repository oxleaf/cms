import { clsx } from "clsx";
import {
  ArrowRightLeft,
  ChevronsUpDown,
  FileText,
  FolderTree,
  Image,
  List,
  PanelLeftClose,
  PanelLeftOpen,
  ScrollText,
  Trash2,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { DataContext } from "../data/context";
import { DescriptionContext } from "../data/resources";
import { panelSections, useSchema, type PanelKind, type SitePlace } from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { pickLabel, t, useLanguage } from "../i18n";
import { useMediaQuery, WIDE } from "../lib/media";
import { UI_STATE_DEBOUNCE_MS } from "../lib/timing";
import { Icon } from "../ui/Icon";
import { RadioMenu } from "../ui/Menu";
import { hasCapability, hasSiteCapability, mayOpenTrash, viewablePanels } from "./access";
import type { TextJson } from "../resource/types";
import { useAdminRouter, type ScreenState } from "./adminRouter";
import { leafPanel } from "./crumbs";
import { useCurrentSite } from "./currentSite";

const PANEL_ICONS: Readonly<Record<PanelKind, LucideIcon>> = {
  tree: FolderTree,
  list: List,
  single: FileText,
};

/** The screens that belong to no site: switching the site keeps them open. */
const SITE_INDEPENDENT: ReadonlySet<string> = new Set([
  "assets",
  "asset.detail",
  "trash",
  "users",
  "user.invite",
  "user.detail",
  "roles",
  "role.detail",
  "audit",
  "account",
  "account.tokens",
]);

/** Where choosing `target` in the site switcher goes, by the rules of the URL scheme. */
export function switchTarget(
  screen: ScreenState,
  from: SitePlace,
  target: SitePlace,
): string | null {
  const name = screen.screen ?? "";
  if (SITE_INDEPENDENT.has(name)) return null;
  const sameGroup = from.group.handle === target.group.handle;
  const keep = (names: readonly string[]): string => {
    const params = new URLSearchParams();
    for (const key of names) {
      const value = screen.query[key];
      if (value !== undefined && value !== "") params.set(key, value);
    }
    const text = params.toString();
    return text === "" ? "" : `?${text}`;
  };
  const site = target.site.handle;
  if (sameGroup && screen.error === null && screen.view === "leaf.edit") {
    const leaf = screen.params["leafId"] ?? "";
    return `/admin/sites/${site}/leaves/${leaf}${keep(["tab", "preview", "device"])}`;
  }
  if (sameGroup && screen.error === null && name === "panel") {
    const panel = screen.params["panel"] ?? "";
    return `/admin/sites/${site}/panels/${panel}${keep(Object.keys(screen.query))}`;
  }
  return `/admin/sites/${site}`;
}

/**
 * Choosing a site, as the site switcher does: the target of the URL scheme's rules, or on a screen
 * of no site only the stored current site. Returns whether it navigated.
 */
export function useSwitchSite(): (handle: string) => boolean {
  const schema = useSchema();
  const store = useSessionStore();
  const data = useContext(DataContext);
  const router = useAdminRouter();
  const screen = router.useScreen();
  const place = useCurrentSite();
  return (handle) => {
    if (schema === null || place === null || handle === place.site.handle) return false;
    const group = schema.site_groups.find((entry) =>
      entry.sites.some((site) => site.handle === handle),
    );
    const site = group?.sites.find((entry) => entry.handle === handle);
    if (group === undefined || site === undefined) return false;
    const to = switchTarget(screen, place, { site, group });
    if (to === null) {
      // A screen of no site stays open; only the stored current site changes.
      const current = store?.get();
      if (current !== null && current !== undefined) {
        store?.set({ ...current, ui_state: { ...current.ui_state, last_site: handle } });
      }
      void data?.session("ui_state_set", { last_site: handle }).catch(() => undefined);
      return false;
    }
    void router.navigate(to);
    return true;
  };
}

/** The site switcher: the current site, and a menu of every site the user may access. */
function SiteSwitcher({ place, collapsed }: { place: SitePlace; collapsed: boolean }) {
  const schema = useSchema();
  const session = useSession();
  const switchSite = useSwitchSite();
  const navigated = useRef(false);
  if (schema === null || session === null) return null;
  const accessible = new Set(session.access.sites.map((entry) => entry.site));
  const groups = schema.site_groups
    .map((group) => ({
      label: group.name,
      items: group.sites
        .filter((site) => accessible.has(site.handle))
        .map((site) => ({ value: site.handle, label: `${site.name} · ${site.locale}` })),
    }))
    .filter((group) => group.items.length > 0);
  const choose = (handle: string) => {
    if (switchSite(handle)) navigated.current = true;
  };
  return (
    <RadioMenu
      label={t("nav.switchSite", { group: place.group.name, site: place.site.name })}
      value={place.site.handle}
      groups={groups}
      onValueChange={choose}
      restoreFocus={() => {
        const restore = !navigated.current;
        navigated.current = false;
        return restore;
      }}
      triggerClassName="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-surface-sunken data-popup-open:bg-surface-sunken"
      trigger={
        <>
          <span className={clsx("flex min-w-0 flex-1 flex-col", collapsed && "sr-only")}>
            {/* The space keeps the visible text "{group} {site}" inside the accessible name. */}
            <span className="truncate text-xs text-muted">{`${place.group.name} `}</span>
            <span className="truncate text-base font-medium text-text">{place.site.name}</span>
          </span>
          <Icon icon={ChevronsUpDown} name="chevrons-up-down" />
        </>
      }
    />
  );
}

/** An extension's text, which the server resolved to the admin language. */
function plain(text: TextJson): string {
  return "text" in text ? text.text : "";
}

/** `aria-current="page"` for the link of the current screen. */
function isCurrent(match: boolean): "page" | undefined {
  return match ? "page" : undefined;
}

/** One link of the sidebar: an icon and the name, which stays the accessible name when collapsed. */
function NavLink({
  to,
  icon,
  current,
  collapsed,
  children,
}: {
  to: string;
  icon: LucideIcon;
  current: "page" | "true" | undefined;
  collapsed: boolean;
  children: string;
}) {
  const RouterLink = useAdminRouter().Link;
  return (
    <li>
      <RouterLink
        to={to}
        aria-current={current}
        title={collapsed ? children : undefined}
        className={clsx(
          "flex h-8 items-center gap-2 rounded-md px-2 text-base text-text hover:bg-surface-sunken",
          current !== undefined && "bg-accent-subtle font-medium",
          collapsed && "justify-center",
        )}
      >
        <Icon icon={icon} name="nav" />
        <span className={clsx("truncate", collapsed && "sr-only")}>{children}</span>
      </RouterLink>
    </li>
  );
}

function Group({
  heading,
  collapsed,
  children,
}: {
  heading?: string;
  collapsed: boolean;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1 px-2 py-2">
      {heading === undefined ? null : (
        <h2 className={clsx("px-2 text-xs font-medium text-muted", collapsed && "sr-only")}>
          {heading}
        </h2>
      )}
      <ul className="flex flex-col gap-0.5">{children}</ul>
    </div>
  );
}

/**
 * The sidebar: the site switcher, the panels of the current site's group under their headings,
 * the links to the screens the user may open, and the collapse button.
 */
export function Sidebar() {
  const session = useSession();
  const store = useSessionStore();
  const schema = useSchema();
  const data = useContext(DataContext);
  const language = useLanguage();
  const place = useCurrentSite();
  const screen = useAdminRouter().useScreen();
  const { nav } = useContext(DescriptionContext);
  const [stored, setCollapsed] = useState(session?.ui_state.sidebar_collapsed ?? false);
  // Below 1280 pixels the sidebar starts collapsed whatever the stored preference, and expanding
  // it lays it over the content until the next screen.
  const wide = useMediaQuery(WIDE);
  // The screen on which the overlay was opened: another screen closes it.
  const [overlayOn, setOverlayOn] = useState<ScreenState | null>(null);
  const overlay = !wide && overlayOn === screen;
  const collapsed = wide ? stored : !overlay;
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );

  const toggle = () => {
    if (!wide) {
      setOverlayOn(overlay ? null : screen);
      return;
    }
    const next = !collapsed;
    setCollapsed(next);
    const current = store?.get();
    if (current !== null && current !== undefined) {
      store?.set({ ...current, ui_state: { ...current.ui_state, sidebar_collapsed: next } });
    }
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      void data?.session("ui_state_set", { sidebar_collapsed: next }).catch(() => undefined);
    }, UI_STATE_DEBOUNCE_MS);
  };

  let content: ReactNode = null;
  if (session !== null && schema !== null && place !== null) {
    const site = place.site.handle;
    const viewable = new Set(viewablePanels(session, site));
    const ownPanel = leafPanel(screen);
    const currentPanel = screen.screen === "panel" ? screen.params["panel"] : undefined;
    const sections = panelSections(schema, place.group.handle)
      .map((section) => ({
        heading: pickLabel(section.heading, language),
        panels: section.panels.filter((panel) => viewable.has(panel.handle)),
      }))
      .filter((section) => section.panels.length > 0);
    const name = screen.screen ?? "";
    // The resource of an extension screen: `aria-current` "page" on its index, "true" below it.
    const shown = name.startsWith("resource.")
      ? `${screen.params["namespace"] ?? ""}.${screen.params["resource"] ?? ""}`
      : "";
    content = (
      <>
        <div className="border-b border-border-default p-2">
          <SiteSwitcher place={place} collapsed={collapsed} />
        </div>
        <div className="flex-1 overflow-y-auto">
          {sections.map((section) => (
            <Group key={section.heading} heading={section.heading} collapsed={collapsed}>
              {section.panels.map((panel) => (
                <NavLink
                  key={panel.handle}
                  to={`/admin/sites/${site}/panels/${panel.handle}`}
                  icon={PANEL_ICONS[panel.kind]}
                  collapsed={collapsed}
                  current={
                    currentPanel === panel.handle
                      ? "page"
                      : ownPanel === panel.handle
                        ? "true"
                        : undefined
                  }
                >
                  {pickLabel(panel.label, language)}
                </NavLink>
              ))}
            </Group>
          ))}
          {nav.map((group) => (
            <Group key={group.namespace} heading={plain(group.heading)} collapsed={collapsed}>
              {group.items.map((item) => (
                <NavLink
                  key={item.resource}
                  to={`/admin${item.path}`}
                  icon={List}
                  collapsed={collapsed}
                  current={
                    shown !== item.resource
                      ? undefined
                      : name === "resource.index"
                        ? "page"
                        : "true"
                  }
                >
                  {plain(item.label)}
                </NavLink>
              ))}
            </Group>
          ))}
          <div className="border-t border-border-default" />
          <Group collapsed={collapsed}>
            {hasCapability(session, "assets.view") ? (
              <NavLink
                to="/admin/assets"
                icon={Image}
                collapsed={collapsed}
                current={isCurrent(name === "assets")}
              >
                {t("nav.assets")}
              </NavLink>
            ) : null}
            {hasSiteCapability(session, site, "redirects.view") ? (
              <NavLink
                to={`/admin/sites/${site}/redirects`}
                icon={ArrowRightLeft}
                collapsed={collapsed}
                current={isCurrent(name === "redirects")}
              >
                {t("nav.redirects")}
              </NavLink>
            ) : null}
            {mayOpenTrash(session) ? (
              <NavLink
                to="/admin/trash"
                icon={Trash2}
                collapsed={collapsed}
                current={isCurrent(name === "trash")}
              >
                {t("nav.trash")}
              </NavLink>
            ) : null}
          </Group>
          {hasCapability(session, "users.manage") || hasCapability(session, "audit.view") ? (
            <>
              <div className="border-t border-border-default" />
              <Group collapsed={collapsed}>
                {hasCapability(session, "users.manage") ? (
                  <NavLink
                    to="/admin/users"
                    icon={Users}
                    collapsed={collapsed}
                    current={isCurrent(name === "users")}
                  >
                    {t("nav.users")}
                  </NavLink>
                ) : null}
                {hasCapability(session, "audit.view") ? (
                  <NavLink
                    to="/admin/audit"
                    icon={ScrollText}
                    collapsed={collapsed}
                    current={isCurrent(name === "audit")}
                  >
                    {t("nav.audit")}
                  </NavLink>
                ) : null}
              </Group>
            </>
          ) : null}
        </div>
        <div className="border-t border-border-default p-2">
          <button
            type="button"
            aria-expanded={!collapsed}
            onClick={toggle}
            className={clsx(
              "flex h-8 w-full items-center gap-2 rounded-md px-2 text-base text-muted hover:bg-surface-sunken",
              collapsed && "justify-center",
            )}
          >
            <Icon icon={collapsed ? PanelLeftOpen : PanelLeftClose} name="collapse" />
            <span className={clsx(collapsed && "sr-only")}>
              {collapsed ? t("nav.expand") : t("nav.collapse")}
            </span>
          </button>
        </div>
      </>
    );
  }

  const sidebar = (
    <nav
      aria-label={t("nav.main")}
      onKeyDown={(event) => {
        if (overlay && event.key === "Escape") setOverlayOn(null);
      }}
      className={clsx(
        "flex h-screen shrink-0 flex-col border-r border-border-default bg-surface",
        collapsed ? "w-14" : "w-60",
        overlay ? "fixed top-0 left-0 z-30 shadow-modal" : "sticky top-0",
      )}
    >
      {content}
    </nav>
  );
  // The collapsed width stays in the layout while the expanded sidebar lies over the content.
  return overlay ? (
    <>
      <div aria-hidden="true" className="w-14 shrink-0" />
      {sidebar}
    </>
  ) : (
    sidebar
  );
}

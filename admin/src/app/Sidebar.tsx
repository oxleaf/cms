import { clsx } from "clsx";
import {
  ArrowRightLeft,
  Bot,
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
import { BrandLogo, BrandMark } from "../ui/BrandLogo";
import { IconButton } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { RadioMenu } from "../ui/Menu";
import { initials } from "../ui/Avatar";
import { hasCapability, hasSiteCapability, mayOpenTrash, viewablePanels } from "./access";
import type { TextJson } from "../resource/types";
import { useAdminRouter, type ScreenState } from "./adminRouter";
import { leafPanel } from "./crumbs";
import { useCurrentSite } from "./currentSite";
import { canOpenShortcuts, openShortcuts } from "./overlayBridge";
import { UserMenu } from "./UserMenu";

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
      triggerClassName={clsx(
        "flex h-[52px] w-full items-center gap-2.5 text-left hover:bg-surface-sunken data-popup-open:bg-surface-sunken",
        collapsed ? "justify-center" : "px-4",
      )}
      trigger={
        <>
          {/* The initials stand for the group, which the button's name holds. */}
          <span
            aria-hidden="true"
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-sm bg-text text-xs font-medium text-inverse"
          >
            {initials(place.group.name)}
          </span>
          <span className={clsx("flex min-w-0 flex-1 flex-col", collapsed && "sr-only")}>
            {/* The space keeps the visible text "{group} {site}" inside the accessible name. */}
            <span className="truncate text-xs text-muted">{`${place.group.name} `}</span>
            <span className="truncate text-base font-medium text-text">{place.site.name}</span>
          </span>
          {collapsed ? null : (
            <span className="text-muted">
              <Icon icon={ChevronsUpDown} name="chevrons-up-down" />
            </span>
          )}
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

/**
 * One link of the sidebar: an icon and the name, which stays the accessible name when collapsed.
 * Its left edge is the group's 1.5 px rule; the current link draws that rule in the text colour.
 */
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
  const active = current !== undefined;
  return (
    <li>
      <RouterLink
        to={to}
        aria-current={current}
        title={collapsed ? children : undefined}
        className={clsx(
          "flex h-8 items-center gap-2.5 text-base transition-colors duration-(--duration-fast)",
          collapsed ? "mx-2 justify-center rounded-sm" : "-ml-[1.5px] border-l-[1.5px] px-3",
          active
            ? "border-text bg-surface font-medium text-text"
            : "border-transparent text-muted hover:bg-surface-sunken hover:text-text",
          collapsed &&
            active &&
            "relative before:absolute before:inset-y-0 before:left-0 before:w-[1.5px] before:bg-text",
        )}
      >
        <Icon icon={icon} name="nav" />
        <span className={clsx("truncate", collapsed && "sr-only")}>{children}</span>
      </RouterLink>
    </li>
  );
}

/** A group of links under a heading; the links share one continuous rule on their left. */
function Group({
  heading,
  collapsed,
  children,
}: {
  heading: string;
  collapsed: boolean;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <h2 className={clsx("px-4 text-xs text-muted", collapsed && "sr-only")}>{heading}</h2>
      <ul
        className={clsx(
          "flex flex-col",
          collapsed ? "gap-0.5" : "mr-4 ml-4 border-l-[1.5px] border-border-default",
        )}
      >
        {children}
      </ul>
    </div>
  );
}

/**
 * A crosshair marker: two 1 px lines, 9 px long, where the sidebar's right hairline meets a
 * horizontal hairline of the shell (admin-visual.md 4.3).
 */
function Crosshair({ className }: { className: string }) {
  return (
    <span
      aria-hidden="true"
      data-crosshair=""
      className={clsx(
        "pointer-events-none absolute -right-1 z-10 size-[9px] before:absolute before:top-1 before:left-0 before:h-px before:w-[9px] before:bg-border-raised after:absolute after:top-0 after:left-1 after:h-[9px] after:w-px after:bg-border-raised",
        className,
      )}
    />
  );
}

/**
 * The sidebar: the brand row with the collapse button, the site switcher, the panels of the current
 * site's group under their headings, the groups "Library" and "Admin" with the links the user may
 * open, the user menu at the bottom, and the shell's two crosshair markers.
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
    const library = [
      hasCapability(session, "assets.view") ? (
        <NavLink
          key="assets"
          to="/admin/assets"
          icon={Image}
          collapsed={collapsed}
          current={isCurrent(name === "assets")}
        >
          {t("nav.assets")}
        </NavLink>
      ) : null,
      mayOpenTrash(session) ? (
        <NavLink
          key="trash"
          to="/admin/trash"
          icon={Trash2}
          collapsed={collapsed}
          current={isCurrent(name === "trash")}
        >
          {t("nav.trash")}
        </NavLink>
      ) : null,
    ].filter((link) => link !== null);
    content = (
      <>
        <div className="border-b border-border-default">
          <SiteSwitcher place={place} collapsed={collapsed} />
        </div>
        <div className="flex flex-1 flex-col gap-4 overflow-y-auto py-4">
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
          {library.length > 0 ? (
            <Group heading={t("nav.group.library")} collapsed={collapsed}>
              {library}
            </Group>
          ) : null}
          <Group heading={t("nav.group.admin")} collapsed={collapsed}>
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
            <NavLink
              to="/admin/account/tokens"
              icon={Bot}
              collapsed={collapsed}
              current={isCurrent(name === "account.tokens")}
            >
              {t("nav.tokens")}
            </NavLink>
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
        </div>
      </>
    );
  }

  const collapseButton = (
    <IconButton
      label={collapsed ? t("nav.expand") : t("nav.collapse")}
      aria-expanded={!collapsed}
      onClick={toggle}
      className="text-muted hover:text-text"
    >
      <Icon icon={collapsed ? PanelLeftOpen : PanelLeftClose} name="collapse" />
    </IconButton>
  );

  const sidebar = (
    <nav
      aria-label={t("nav.main")}
      onKeyDown={(event) => {
        if (overlay && event.key === "Escape") setOverlayOn(null);
      }}
      className={clsx(
        "relative z-20 flex h-screen shrink-0 flex-col border-r border-border-default bg-bg",
        collapsed ? "w-14" : "w-60",
        overlay ? "fixed top-0 left-0 z-30 shadow-modal" : "sticky top-0",
      )}
    >
      <div
        className={clsx(
          "flex h-12 shrink-0 items-center border-b border-border-default",
          collapsed ? "justify-center" : "justify-between pr-2 pl-4",
        )}
      >
        {collapsed ? <BrandMark size={20} /> : <BrandLogo height={20} />}
        {collapsed ? null : collapseButton}
      </div>
      {content}
      {collapsed ? <div className="flex justify-center pb-2">{collapseButton}</div> : null}
      {session === null ? null : (
        <div className="border-t border-border-default">
          <UserMenu
            collapsed={collapsed}
            onShortcuts={(opener) => {
              if (canOpenShortcuts()) openShortcuts(opener());
            }}
          />
        </div>
      )}
      <Crosshair className="top-[43px]" />
      <Crosshair className="bottom-[60px]" />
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

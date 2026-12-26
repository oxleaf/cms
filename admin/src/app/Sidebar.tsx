import { clsx } from "clsx";
import {
  ChevronDown,
  ChevronsUpDown,
  List,
  PanelLeftClose,
  PanelLeftOpen,
  X,
  type LucideIcon,
} from "lucide-react";
import { useContext, useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { DataContext } from "../data/context";
import { DescriptionContext } from "../data/resources";
import { panelSections, useSchema, type SitePlace } from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { pickLabel, t, useLanguage } from "../i18n";
import { RAIL, useMediaQuery, WIDE } from "../lib/media";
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
import { PANEL_ICONS, SCREEN_ICONS } from "./navIcons";
import { canOpenShortcuts, openShortcuts } from "./overlayBridge";
import { UserMenu } from "./UserMenu";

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

/**
 * The site switcher: the current site, and a menu of every site the user may access. `look` is the
 * sidebar's row, the rail's tile, or the site's name in the header of a phone.
 */
export function SiteSwitcher({
  place,
  look,
}: {
  place: SitePlace;
  look: "row" | "tile" | "header";
}) {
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
      sheetTitle={t("nav.sites")}
      triggerClassName={clsx(
        "flex items-center text-left hover:bg-surface-sunken data-popup-open:bg-surface-sunken",
        look === "row" && "h-[79px] w-full gap-[11px] px-[21px]",
        look === "tile" && "h-[69px] w-full justify-center",
        look === "header" && "h-11 min-w-0 gap-[7px] rounded-md px-1.5",
      )}
      trigger={
        look === "header" ? (
          <>
            <span className="shrink-0">
              <BrandMark size={21} />
            </span>
            <span className="truncate text-md font-medium text-text">{place.site.name}</span>
            <span className="shrink-0 text-muted">
              <Icon icon={ChevronDown} name="chevron-down" />
            </span>
          </>
        ) : (
          <>
            {/* The initials stand for the group, which the button's name holds. */}
            <span
              aria-hidden="true"
              className="inline-flex size-8 shrink-0 items-center justify-center rounded-sm bg-text text-xs font-semibold text-inverse"
            >
              {initials(place.group.name)}
            </span>
            <span className={clsx("flex min-w-0 flex-1 flex-col", look === "tile" && "sr-only")}>
              {/* The space keeps the visible text "{group} {site}" inside the accessible name. */}
              <span className="truncate text-base font-medium text-text">{`${place.group.name} `}</span>
              <span className="truncate text-xs text-muted">{place.site.name}</span>
            </span>
            {look === "tile" ? null : (
              <span className="text-muted">
                <Icon icon={ChevronsUpDown} name="chevrons-up-down" />
              </span>
            )}
          </>
        )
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
 * Its left edge is the group's rule, which the current link draws in the accent colour.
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
          "flex h-9 items-center gap-[11px] border-l-2 pr-3 pl-[11px] text-base transition-colors duration-(--duration-fast) max-md:h-11 max-md:text-md",
          collapsed ? "justify-center pr-[13px] [&>svg]:size-[18px]" : "-ml-px [&>svg]:size-[17px]",
          active
            ? "border-accent bg-surface font-semibold text-text [&>svg]:text-accent"
            : "border-transparent text-body hover:bg-surface-sunken hover:text-text [&>svg]:text-muted",
        )}
      >
        <Icon icon={icon} name="nav" />
        <span className={clsx("truncate", collapsed && "sr-only")}>{children}</span>
      </RouterLink>
    </li>
  );
}

/**
 * A group of links under a heading; the links share one continuous rule on their left. In the rail
 * the heading is for assistive technology only, and a rule divides the groups.
 */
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
    <div
      className={clsx(
        "relative flex flex-col",
        collapsed
          ? "not-first:border-t not-first:border-border-default not-first:pt-[11px]"
          : "gap-1.5",
      )}
    >
      <h2 className={clsx("text-xs font-medium text-muted", collapsed && "sr-only")}>{heading}</h2>
      <ul
        className={clsx("flex flex-col", collapsed ? "gap-[3px]" : "border-l border-border-raised")}
      >
        {children}
      </ul>
    </div>
  );
}

export interface SidebarProps {
  /** Below 1280 px: the navigation lies open over the screen. */
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The header's button that opens it on a phone, which gets the focus back. */
  menuButton: RefObject<HTMLButtonElement | null>;
}

/**
 * The main navigation: the brand row, the site switcher, the panels of the current site's group
 * under their headings, the groups "Library" and "Admin" with the links the user may open, the
 * button that expands and collapses it, and the user menu. Only the links scroll, so the button
 * keeps its place in every state.
 *
 * From 1280 px it stands open or collapsed to a rail, as the user last chose. From 768 px it is a
 * rail, and below that it is not shown; `open` then lays it over the screen, whatever the stored
 * choice, which it never changes. The shell makes the rest of the page inert meanwhile.
 */
export function Sidebar({ open, onOpenChange, menuButton }: SidebarProps) {
  const session = useSession();
  const store = useSessionStore();
  const schema = useSchema();
  const data = useContext(DataContext);
  const language = useLanguage();
  const place = useCurrentSite();
  const screen = useAdminRouter().useScreen();
  const { nav } = useContext(DescriptionContext);
  const [stored, setCollapsed] = useState(session?.ui_state.sidebar_collapsed ?? false);
  const wide = useMediaQuery(WIDE);
  const phone = !useMediaQuery(RAIL);
  const overlay = !wide && open;
  const collapsed = wide ? stored : !overlay;
  const closeButton = useRef<HTMLButtonElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );

  // Escape closes the overlay wherever the focus is, but first a menu that is open in it.
  useEffect(() => {
    if (!overlay) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && document.querySelector('[role="menu"]') === null) {
        onOpenChange(false);
      }
    };
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [overlay, onOpenChange]);
  // On a phone the button that opened it is in the header, so the focus moves in and back out. A
  // screen it navigated to takes the focus after this.
  const drawer = overlay && phone;
  const wasDrawer = useRef(false);
  useEffect(() => {
    if (drawer) {
      closeButton.current?.focus();
    } else if (
      wasDrawer.current &&
      (document.activeElement === null || document.activeElement === document.body)
    ) {
      menuButton.current?.focus();
    }
    wasDrawer.current = drawer;
  }, [drawer, menuButton]);

  const toggle = () => {
    if (!wide) {
      onOpenChange(!overlay);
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
          icon={SCREEN_ICONS.assets}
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
          icon={SCREEN_ICONS.trash}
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
          <SiteSwitcher place={place} look={collapsed ? "tile" : "row"} />
        </div>
        <div
          className={clsx(
            "flex flex-1 flex-col overflow-y-auto overscroll-contain",
            collapsed
              ? "gap-2.5 px-2.5 pt-3.5 pb-3"
              : "gap-[21px] pt-5 pr-4 pb-3 pl-[21px] max-md:gap-2 max-md:pt-[11px]",
          )}
        >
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
                icon={SCREEN_ICONS.users}
                collapsed={collapsed}
                current={isCurrent(name === "users")}
              >
                {t("nav.users")}
              </NavLink>
            ) : null}
            <NavLink
              to="/admin/account/tokens"
              icon={SCREEN_ICONS.tokens}
              collapsed={collapsed}
              current={isCurrent(name === "account.tokens")}
            >
              {t("nav.tokens")}
            </NavLink>
            {hasSiteCapability(session, site, "redirects.view") ? (
              <NavLink
                to={`/admin/sites/${site}/redirects`}
                icon={SCREEN_ICONS.redirects}
                collapsed={collapsed}
                current={isCurrent(name === "redirects")}
              >
                {t("nav.redirects")}
              </NavLink>
            ) : null}
            {hasCapability(session, "audit.view") ? (
              <NavLink
                to="/admin/audit"
                icon={SCREEN_ICONS.audit}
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

  if (phone && !overlay) return null;
  return (
    // The column of the page the navigation stands in; it keeps its width under the overlay.
    <div className={clsx("shrink-0 max-md:w-0", wide && !stored ? "w-60" : "w-16")}>
      {overlay ? (
        <div
          aria-hidden="true"
          data-backdrop=""
          className="fixed inset-0 z-30 touch-none bg-overlay"
          onMouseDown={(event) => {
            // A press outside closes it and leaves the focus where it is.
            event.preventDefault();
          }}
          onClick={() => {
            onOpenChange(false);
          }}
        />
      ) : null}
      <nav
        aria-label={t("nav.main")}
        data-dense=""
        // The screens' shortcuts leave their form alone while it covers them (lib/shortcuts).
        {...(overlay ? { "data-modal": "", "data-open": "" } : {})}
        className={clsx(
          "fixed inset-y-0 left-0 z-20 flex h-dvh flex-col border-r border-border-default bg-nav",
          collapsed ? "w-16" : "w-60 max-md:w-[min(20.25rem,calc(100vw-3rem))]",
          overlay && "z-30! shadow-modal",
        )}
      >
        <div
          className={clsx(
            "flex h-15 shrink-0 items-center border-b border-border-default",
            collapsed ? "justify-center" : "justify-between pr-2 pl-[21px]",
          )}
        >
          {collapsed ? <BrandMark size={24} /> : <BrandLogo height={22} />}
          {phone ? (
            <IconButton
              ref={closeButton}
              label={t("nav.closeMenu")}
              onClick={() => {
                onOpenChange(false);
              }}
            >
              <Icon icon={X} name="x" />
            </IconButton>
          ) : null}
        </div>
        {content}
        {phone ? null : (
          <button
            type="button"
            aria-label={collapsed ? t("nav.expand") : t("nav.collapse")}
            aria-expanded={!collapsed}
            title={collapsed ? t("nav.expand") : undefined}
            onClick={toggle}
            className="mt-auto flex h-13 w-full shrink-0 items-center gap-3 pl-[23px] text-base text-body hover:bg-surface-sunken hover:text-text [&>svg]:size-[18px] [&>svg]:shrink-0 [&>svg]:text-muted"
          >
            <Icon icon={collapsed ? PanelLeftOpen : PanelLeftClose} name="collapse" />
            {collapsed ? null : <span className="truncate">{t("nav.collapse")}</span>}
          </button>
        )}
        {session === null ? null : (
          <div className="border-t border-border-default">
            <UserMenu
              collapsed={collapsed}
              onShortcuts={(opener) => {
                if (!canOpenShortcuts()) return;
                const from = opener();
                if (overlay) onOpenChange(false);
                openShortcuts(from);
              }}
            />
          </div>
        )}
      </nav>
    </div>
  );
}

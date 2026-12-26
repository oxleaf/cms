// The signed-in chrome: the sidebar (with the user menu at its bottom), and the header with the
// breadcrumbs and the search button. The header also owns the global shortcuts: Mod+K opens the
// command palette and "?" the shortcuts dialog. Both open in chunks of their own, loaded on first
// use with the one-reload rule of `views.ts`; the user menu opens the shortcuts dialog through
// `overlayBridge`.

import { ArrowLeft, Menu as MenuIcon, Search } from "lucide-react";
import { useEffect, useRef, useState, type ComponentType, type RefObject } from "react";
import { useSchema } from "../data/schema";
import { t, useLanguage } from "../i18n";
import { RAIL, useMediaQuery } from "../lib/media";
import { isEditable, isShortcut, keyShortcuts, modalOpen, shortcutText } from "../lib/shortcuts";
import { Breadcrumbs } from "../ui/Breadcrumbs";
import { IconButton } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import { useToasts } from "../ui/Toast";
import { useAdminRouter } from "./adminRouter";
import { crumbsFor } from "./crumbs";
import { useCurrentSite } from "./currentSite";
import { screenIcon } from "./navIcons";
import { provideShortcuts } from "./overlayBridge";
import { SiteSwitcher } from "./Sidebar";
import { UserMenu } from "./UserMenu";
import { DOCUMENT_PAGE, loadChunk } from "./chunks";

export { Sidebar } from "./Sidebar";

/** What the palette and the shortcuts dialog are given. */
export interface OverlayProps {
  open: boolean;
  /** Closes it; `navigating` leaves focus to the screen the palette opens. */
  onClose: (navigating?: boolean) => void;
  /** Where focus goes when it closes. */
  finalFocus: () => HTMLElement | boolean | null;
  /** Opens the shortcuts dialog in its place (the palette's action "Keyboard shortcuts"). */
  onShortcuts: () => void;
}

type OverlayKind = "palette" | "shortcuts";

/** How the palette and the shortcuts dialog are imported; tests replace them. */
export const OVERLAY_IMPORTERS: Record<
  OverlayKind,
  () => Promise<{ default: ComponentType<OverlayProps> }>
> = {
  palette: () => import("../palette/Palette"),
  shortcuts: () => import("./ShortcutsDialog"),
};

interface OverlayState {
  kind: OverlayKind;
  Component: ComponentType<OverlayProps>;
  open: boolean;
  /** The element focused when it opened, which gets focus back. */
  opener: HTMLElement | null;
  /** A new instance per opening, so the palette starts empty. */
  seq: number;
  navigating: boolean;
}

/** The element that has focus, unless it is the page itself. */
function focused(): HTMLElement | null {
  const active = document.activeElement;
  return active instanceof HTMLElement && active !== document.body ? active : null;
}

/**
 * The palette and the shortcuts dialog: which one is open, and the window's shortcuts for them. A
 * chunk that does not load shows the error toast of `error.crash` (the page may reload first).
 */
function useOverlays() {
  const [state, setState] = useState<OverlayState | null>(null);
  const seq = useRef(0);
  const toasts = useToasts();

  const open = (kind: OverlayKind, opener: HTMLElement | null) => {
    loadChunk(OVERLAY_IMPORTERS[kind], DOCUMENT_PAGE).then(
      (module) => {
        seq.current += 1;
        setState({
          kind,
          Component: module.default,
          open: true,
          opener,
          seq: seq.current,
          navigating: false,
        });
      },
      (error: unknown) => {
        console.error(error);
        toasts.error(t("error.crash"));
      },
    );
  };
  const openRef = useRef(open);
  useEffect(() => {
    openRef.current = open;
  });
  useEffect(
    () =>
      provideShortcuts((opener) => {
        openRef.current("shortcuts", opener);
      }),
    [],
  );

  useEffect(() => {
    // The capture phase: Mod+K reaches the palette before an editor or a field can take it.
    const onKeyDown = (event: KeyboardEvent) => {
      if (isShortcut(event, "k")) {
        event.preventDefault();
        event.stopPropagation();
        if (!modalOpen()) openRef.current("palette", focused());
        return;
      }
      if (
        event.key === "?" &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        !event.getModifierState("AltGraph") &&
        !event.defaultPrevented &&
        !isEditable(event.target) &&
        !modalOpen()
      ) {
        event.preventDefault();
        openRef.current("shortcuts", focused());
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, []);

  let overlay = null;
  if (state !== null) {
    const { Component } = state;
    overlay = (
      <Component
        key={`${state.kind}-${String(state.seq)}`}
        open={state.open}
        onClose={(navigating = false) => {
          setState((current) =>
            current === null ? null : { ...current, open: false, navigating },
          );
        }}
        finalFocus={() => {
          if (state.navigating) return false;
          return state.opener?.isConnected === true ? state.opener : true;
        }}
        onShortcuts={() => {
          const opener = state.opener;
          setState((current) => (current === null ? null : { ...current, open: false }));
          open("shortcuts", opener);
        }}
      />
    );
  }
  return { open, overlay };
}

export interface HeaderProps {
  /** Opens the navigation over the screen, on a phone. */
  onMenu: () => void;
  menuButton: RefObject<HTMLButtonElement | null>;
}

/**
 * The header: the breadcrumbs and the search button. On a phone it also stands in for the sidebar:
 * a screen that starts a trail has the menu button and the site switcher, a screen below one links
 * back to the step above it; the search button shows its icon, and the user menu stands beside it.
 */
export function Header({ onMenu, menuButton }: HeaderProps) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const place = useCurrentSite();
  const language = useLanguage();
  const overlays = useOverlays();
  const phone = !useMediaQuery(RAIL);
  const crumbs = crumbsFor(screen, schema, place, language);
  const back = phone
    ? crumbs
        .slice(0, -1)
        .filter((crumb) => crumb.to !== undefined)
        .at(-1)
    : undefined;
  const icon = screenIcon(screen, schema, place);
  const hint = shortcutText(["mod", "k"], {
    ctrl: t("shortcuts.key.ctrl"),
    alt: t("shortcuts.key.alt"),
    enter: t("shortcuts.key.enter"),
  });
  return (
    <header className="sticky top-0 z-10 flex h-header shrink-0 items-center justify-between gap-5 border-b border-border-default bg-nav px-gutter max-md:gap-px max-md:px-2.5 max-md:[&_button>svg]:size-[18px]">
      {!phone ? (
        <Breadcrumbs
          label={t("nav.breadcrumbs")}
          items={crumbs}
          icon={
            icon === null ? undefined : (
              <span className="shrink-0">
                <Icon icon={icon} name="screen" />
              </span>
            )
          }
        />
      ) : back?.to !== undefined ? (
        <nav aria-label={t("nav.breadcrumbs")} className="min-w-0 flex-1">
          <Link
            to={back.to}
            className="inline-flex h-11 max-w-full items-center gap-3.5 px-3.5 text-md font-medium text-body"
          >
            <span className="shrink-0">
              <Icon icon={ArrowLeft} name="arrow-left" />
            </span>
            <span className="truncate">{back.label}</span>
          </Link>
        </nav>
      ) : (
        <div className="flex min-w-0 flex-1 items-center">
          <IconButton ref={menuButton} label={t("nav.openMenu")} onClick={onMenu}>
            <Icon icon={MenuIcon} name="menu" />
          </IconButton>
          {place === null ? null : <SiteSwitcher place={place} look="header" />}
        </div>
      )}
      <button
        type="button"
        aria-keyshortcuts={keyShortcuts("k")}
        onClick={(event) => {
          overlays.open("palette", event.currentTarget);
        }}
        className="inline-flex h-[34px] w-[218px] shrink-0 items-center gap-2 rounded-md border border-border-strong bg-surface pr-[7px] pl-[11px] text-sm text-muted transition-colors duration-(--duration-fast) hover:text-text max-xl:w-45 max-md:size-11 max-md:justify-center max-md:border-transparent max-md:bg-transparent max-md:p-0 max-md:text-body"
      >
        <Icon icon={Search} name="search" />
        <span className="flex-1 text-left max-md:sr-only">{t("nav.search")}</span>
        <kbd className="rounded-sm border border-border-raised px-[5px] py-px font-sans text-xs font-medium text-muted max-md:hidden">
          {hint}
        </kbd>
      </button>
      {phone ? (
        <UserMenu
          collapsed
          inHeader
          onShortcuts={(opener) => {
            overlays.open("shortcuts", opener());
          }}
        />
      ) : null}
      {overlays.overlay}
    </header>
  );
}

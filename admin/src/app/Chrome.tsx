// The signed-in chrome: the sidebar (with the user menu at its bottom), and the header with the
// breadcrumbs and the search button. The header also owns the global shortcuts: Mod+K opens the
// command palette and "?" the shortcuts dialog. Both open in chunks of their own, loaded on first
// use with the one-reload rule of `views.ts`; the user menu opens the shortcuts dialog through
// `overlayBridge`.

import { Search } from "lucide-react";
import { useEffect, useRef, useState, type ComponentType } from "react";
import { useSchema } from "../data/schema";
import { t, useLanguage } from "../i18n";
import { isEditable, isShortcut, keyShortcuts, modalOpen, shortcutText } from "../lib/shortcuts";
import { Breadcrumbs } from "../ui/Breadcrumbs";
import { Icon } from "../ui/Icon";
import { useToasts } from "../ui/Toast";
import { useAdminRouter } from "./adminRouter";
import { crumbsFor } from "./crumbs";
import { useCurrentSite } from "./currentSite";
import { provideShortcuts } from "./overlayBridge";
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

/** The header: the breadcrumbs and the search button. */
export function Header() {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const place = useCurrentSite();
  const language = useLanguage();
  const overlays = useOverlays();
  const hint = shortcutText(["mod", "k"], {
    ctrl: t("shortcuts.key.ctrl"),
    alt: t("shortcuts.key.alt"),
    enter: t("shortcuts.key.enter"),
  });
  return (
    <header className="sticky top-0 z-10 flex h-12 items-center justify-between gap-4 border-b border-border-default bg-bg px-6">
      <Breadcrumbs
        label={t("nav.breadcrumbs")}
        items={crumbsFor(screen, schema, place, language)}
      />
      <button
        type="button"
        aria-keyshortcuts={keyShortcuts("k")}
        onClick={(event) => {
          overlays.open("palette", event.currentTarget);
        }}
        className="inline-flex h-[30px] w-60 shrink-0 items-center gap-2 rounded-md border border-border-strong bg-surface pr-1 pl-2.5 text-base text-muted transition-colors duration-(--duration-fast) hover:text-text"
      >
        <Icon icon={Search} name="search" />
        <span className="flex-1 text-left">{t("nav.search")}</span>
        <kbd className="rounded-sm bg-surface-sunken px-1.5 font-sans text-xs text-muted">
          {hint}
        </kbd>
      </button>
      {overlays.overlay}
    </header>
  );
}

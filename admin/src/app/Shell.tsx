import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { screenErrorView } from "../data/errors";
import { t } from "../i18n";
import { useMediaQuery, WIDE } from "../lib/media";
import { useAdminRouter, type ScreenState } from "./adminRouter";
import { useChrome } from "./chromeLoader";
import { Crash, ErrorBoundary } from "./ErrorBoundary";
import { recordScreen } from "./history";
import { NavigationContext, RouteAnnouncer } from "./ScreenHeading";
import { ChunkLoadError, type ViewComponent } from "./views";

/** Loads a view module by name. */
export type LoadView = (view: string) => Promise<ViewComponent>;

export const ViewLoaderContext = createContext<LoadView | null>(null);

/** The error view of each way a screen load can fail. */
const ERROR_VIEWS = {
  sign_in: "error.load",
  denied: "error.denied",
  not_found: "error.not_found",
  not_allowed: "error.not_allowed",
  load: "error.load",
} as const;

/** The public screens: no sidebar and no header. */
function isPublic(screen: string | null): boolean {
  return screen !== null && screen.startsWith("auth.");
}

/**
 * What identifies a screen for focus management and for mounting its view: the screen and its
 * path parameters, in any order (the boot payload and the router list them differently).
 */
function screenKey(screen: ScreenState): string {
  const kind = screen.error === null ? "view" : "error";
  const params = Object.keys(screen.params)
    .sort()
    .map((name) => [name, screen.params[name]]);
  return `${kind}|${screen.screen ?? ""}|${JSON.stringify(params)}`;
}

/**
 * Counts the in-app navigations to another screen (or other path parameters): a change of the
 * query alone keeps focus, the first screen of the document is not counted.
 */
function useNavigationCount(screen: ScreenState): number {
  const key = screenKey(screen);
  const [state, setState] = useState({ key, seq: 0, first: screen.screen === null });
  if (state.key !== key) {
    // Storing what the previous render saw: React re-renders at once with the new state.
    setState({
      key,
      seq: state.first ? state.seq : state.seq + 1,
      first: screen.screen === null,
    });
  }
  return state.seq;
}

/**
 * The global layout: the skip link, the main navigation, the header with the breadcrumbs, the
 * search button and the user menu, and `main`, which holds the current screen. The public sign-in
 * screens get `main` alone. The navigation and the header load as a chunk of their own. While the
 * navigation lies over the screen, everything beside it is inert.
 */
export function Shell() {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const pending = router.usePending();
  const seq = useNavigationCount(screen);
  const publicScreen = isPublic(screen.screen) && screen.error === null;
  const chrome = useChrome(!publicScreen);
  // Below 1280 px the navigation lies over the screen it was opened on: another screen closes it.
  const wide = useMediaQuery(WIDE);
  const [navOn, setNavOn] = useState<ScreenState | null>(null);
  if (wide && navOn !== null) setNavOn(null);
  const navOpen = !wide && navOn === screen;
  const setNavOpen = useCallback(
    (open: boolean) => {
      setNavOn(open ? screen : null);
    },
    [screen],
  );
  const menuButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (screen.screen !== null) recordScreen(window.location.pathname + window.location.search);
  }, [screen]);

  let content: ReactNode;
  if (pending) {
    content = <div aria-busy="true" className="flex flex-col gap-3" />;
  } else if (screen.error !== null) {
    content = <LazyView view={ERROR_VIEWS[screenErrorView(screen.error.kind)]} props={{}} />;
  } else if (screen.view !== null) {
    // The view is mounted per screen and path parameters: another leaf or panel starts with fresh
    // state, a change of the query alone keeps it (admin-architecture.md 4.5).
    content = (
      <ErrorBoundary key={`${screen.view}|${screenKey(screen)}`}>
        <LazyView view={screen.view} props={screen.props} />
      </ErrorBoundary>
    );
  } else {
    content = null;
  }

  if (publicScreen) {
    return (
      <main
        id="main"
        tabIndex={-1}
        className="flex min-h-screen flex-col items-center justify-center gap-4 overflow-hidden bg-bg p-4"
      >
        {content}
      </main>
    );
  }

  return (
    <NavigationContext.Provider value={seq}>
      <div className="flex min-h-dvh bg-surface text-text">
        <a
          href="#main"
          inert={navOpen}
          onClick={(event) => {
            // Focus moves without a change of the URL, which the router would treat as a visit.
            event.preventDefault();
            document.getElementById("main")?.focus();
          }}
          className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-surface focus:px-3 focus:py-2"
        >
          {t("nav.skip")}
        </a>
        {chrome === null ? null : (
          <chrome.Sidebar open={navOpen} onOpenChange={setNavOpen} menuButton={menuButton} />
        )}
        <div inert={navOpen} className="flex min-w-0 flex-1 flex-col">
          {chrome === null ? null : (
            <chrome.Header
              onMenu={() => {
                setNavOpen(true);
              }}
              menuButton={menuButton}
            />
          )}
          <main id="main" tabIndex={-1} className="flex-1 p-gutter outline-none">
            {content}
          </main>
        </div>
        <RouteAnnouncer />
      </div>
    </NavigationContext.Provider>
  );
}

/** A view module, loaded on first use. A chunk that cannot be loaded shows the crash screen. */
export function LazyView({ view, props }: { view: string; props: Record<string, unknown> }) {
  const load = useContext(ViewLoaderContext);
  const [state, setState] = useState<{ view: string; component: ViewComponent } | "crashed" | null>(
    null,
  );
  useEffect(() => {
    if (load === null) return undefined;
    let active = true;
    load(view).then(
      (component) => {
        if (active) setState({ view, component });
      },
      (error: unknown) => {
        if (active && error instanceof ChunkLoadError) setState("crashed");
        else if (active) setState("crashed");
      },
    );
    return () => {
      active = false;
    };
  }, [load, view]);

  if (state === "crashed") return <Crash />;
  if (state === null || state.view !== view) return null;
  const View = state.component;
  return <View props={props} />;
}

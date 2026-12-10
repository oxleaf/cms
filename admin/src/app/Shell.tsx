import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { screenErrorView } from "../data/errors";
import { useSchema } from "../data/schema";
import { t, useLanguage } from "../i18n";
import { Breadcrumbs } from "../ui/Breadcrumbs";
import { useAdminRouter, type ScreenState } from "./adminRouter";
import { crumbsFor } from "./crumbs";
import { useCurrentSite } from "./currentSite";
import { Crash, ErrorBoundary } from "./ErrorBoundary";
import { recordScreen } from "./history";
import { NavigationContext, RouteAnnouncer } from "./ScreenHeading";
import { Sidebar } from "./Sidebar";
import { UserMenu } from "./UserMenu";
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

/** The header: the breadcrumbs and the user menu. */
function Header() {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const place = useCurrentSite();
  const language = useLanguage();
  return (
    <header className="sticky top-0 z-10 flex h-12 items-center justify-between gap-4 border-b border-border-default bg-surface px-4">
      <Breadcrumbs
        label={t("nav.breadcrumbs")}
        items={crumbsFor(screen, schema, place, language)}
      />
      <UserMenu />
    </header>
  );
}

/**
 * The global layout: the skip link, the main navigation, the header with the breadcrumbs and the
 * user menu, and `main`, which holds the current screen. The public sign-in screens get `main`
 * alone.
 */
export function Shell() {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const pending = router.usePending();
  const seq = useNavigationCount(screen);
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

  if (isPublic(screen.screen) && screen.error === null) {
    return (
      <main
        id="main"
        tabIndex={-1}
        className="flex min-h-screen items-center justify-center bg-bg p-4"
      >
        {content}
      </main>
    );
  }

  return (
    <NavigationContext.Provider value={seq}>
      <div className="flex min-h-screen bg-bg text-text">
        <a
          href="#main"
          onClick={(event) => {
            // Focus moves without a change of the URL, which the router would treat as a visit.
            event.preventDefault();
            document.getElementById("main")?.focus();
          }}
          className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-surface focus:px-3 focus:py-2"
        >
          {t("nav.skip")}
        </a>
        <Sidebar />
        <div className="flex min-w-0 flex-1 flex-col">
          <Header />
          <main id="main" tabIndex={-1} className="flex-1 p-6 outline-none">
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

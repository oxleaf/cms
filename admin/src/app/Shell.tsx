import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { screenErrorView } from "../data/errors";
import { t } from "../i18n";
import { useAdminRouter } from "./adminRouter";
import { Crash, ErrorBoundary } from "./ErrorBoundary";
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
 * The global layout: the skip link, the main navigation, the header with the user menu, and
 * `main`, which holds the current screen. The public sign-in screens get `main` alone.
 */
export function Shell({ navigation }: { navigation?: ReactNode }) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const pending = router.usePending();

  let content: ReactNode;
  if (pending) {
    content = <div aria-busy="true" />;
  } else if (screen.error !== null) {
    content = <LazyView view={ERROR_VIEWS[screenErrorView(screen.error.kind)]} props={{}} />;
  } else if (screen.view !== null) {
    content = (
      <ErrorBoundary key={screen.view}>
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
    <div className="flex min-h-screen bg-bg text-text">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-surface focus:px-3 focus:py-2"
      >
        {t("nav.skip")}
      </a>
      <nav
        aria-label={t("nav.main")}
        className="flex w-60 shrink-0 flex-col border-r border-border-default bg-surface"
      >
        {navigation}
      </nav>
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-12 items-center justify-end gap-2 border-b border-border-default bg-surface px-4">
          <UserMenu />
        </header>
        <main id="main" tabIndex={-1} className="flex-1 p-6 outline-none">
          {content}
        </main>
      </div>
    </div>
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

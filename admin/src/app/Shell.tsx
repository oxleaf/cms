import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { screenErrorView } from "../data/errors";
import { t } from "../i18n";
import { useAdminRouter } from "./adminRouter";
import { Crash, ErrorBoundary } from "./ErrorBoundary";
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

/** The global layout: the main navigation and `main`, which holds the current screen. */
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

  return (
    <div className="oxleaf-shell">
      <nav aria-label={t("nav.main")}>{navigation}</nav>
      <main>{content}</main>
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

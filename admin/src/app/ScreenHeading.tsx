import {
  createContext,
  useContext,
  useEffect,
  useRef,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { t } from "../i18n";
import { useAdminRouter } from "./adminRouter";
import { useCurrentSite } from "./currentSite";

/**
 * The number of in-app navigations to another screen since the document loaded. The shell
 * provides it; a screen's heading takes focus when it renders for a navigation it has not
 * handled yet.
 */
export const NavigationContext = createContext(0);

let handled = 0;
let announcement = "";
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Puts `text` into the visually hidden route announcer. */
export function announce(text: string): void {
  announcement = text;
  for (const listener of listeners) listener();
}

/** The visually hidden live region that announces the new document title after a route change. */
export function RouteAnnouncer() {
  const text = useSyncExternalStore(
    subscribe,
    () => announcement,
    () => announcement,
  );
  return (
    <div role="status" className="sr-only">
      {text}
    </div>
  );
}

/**
 * The screen's one `h1`. It sets `document.title` to "{title} · {site} · Oxleaf" on a site's
 * screen and "{title} · Oxleaf" elsewhere, and after an in-app navigation it takes focus and
 * announces the new title.
 */
export function ScreenHeading({
  title,
  children,
  className,
  id,
}: {
  title: string;
  children?: ReactNode;
  className?: string;
  /** The heading's DOM id, for a container named by it. */
  id?: string;
}) {
  const seq = useContext(NavigationContext);
  const screen = useAdminRouter().useScreen();
  const place = useCurrentSite();
  const ref = useRef<HTMLHeadingElement>(null);
  const screenSite = screen.params["site"];
  const siteName =
    screenSite !== undefined && place?.site.handle === screenSite ? place.site.name : undefined;
  useEffect(() => {
    document.title =
      siteName === undefined
        ? t("document.title", { screen: title })
        : t("document.titleSite", { screen: title, site: siteName });
    if (seq > handled) {
      handled = seq;
      ref.current?.focus();
      announce(document.title);
    }
  }, [title, siteName, seq]);
  return (
    <h1
      ref={ref}
      id={id}
      tabIndex={-1}
      className={className ?? "text-xl font-semibold text-text outline-none"}
    >
      {children ?? title}
    </h1>
  );
}

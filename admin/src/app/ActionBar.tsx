import { clsx } from "clsx";
import { useEffect, useRef, type HTMLAttributes, type ReactNode } from "react";
import { RAIL, useMediaQuery } from "../lib/media";
import { ScreenHeading } from "./ScreenHeading";

/**
 * The action bar of a screen: the `h1` with what belongs to it on the left and the screen's
 * actions on the right, on `surface` across the full width of `main`, with a hairline below
 * (admin-visual.md 4.4). `sticky` keeps it under the header while the screen scrolls.
 */
export function ActionBar({
  sticky = false,
  className,
  children,
  ...rest
}: HTMLAttributes<HTMLDivElement> & { sticky?: boolean; children: ReactNode }) {
  return (
    <div
      {...rest}
      className={clsx(
        "-mx-gutter -mt-gutter flex min-h-bar flex-wrap items-center gap-x-3 gap-y-2 border-b border-border-default bg-surface px-gutter py-4",
        sticky && "sticky top-header z-10",
        className,
      )}
    >
      {children}
    </div>
  );
}

/** The top and the height of what fills the screen under an editor's bar, however high that is. */
export const UNDER_BAR = {
  top: "top-[calc(var(--spacing-header)+var(--bar-height,var(--spacing-bar)))]",
  height: "h-[calc(100dvh-var(--spacing-header)-var(--bar-height,var(--spacing-bar)))]",
  minHeight: "xl:min-h-[calc(100dvh-var(--spacing-header)-var(--bar-height,var(--spacing-bar)))]",
} as const;

/**
 * The action bar of an editor: the title with what belongs to it (`meta`) on the left, the actions
 * and the menu on the right, under the header while the screen scrolls. On a phone it scrolls away
 * with the title, and its actions are pinned to the bottom of the screen. Below 1280 px `meta` has
 * a row of its own, so that the first edit, which adds the save state and lengthens "Publish", does
 * not move the form. The bar's height is `--bar-height` on its parent, since a long title takes
 * a second line; a bar that stays in view cuts it off after that.
 */
export function EditorBar({
  title,
  headingId,
  lead,
  meta,
  actions,
  menu,
}: {
  title: string;
  headingId?: string;
  /** Comes before the title: a skip link. */
  lead?: ReactNode;
  meta?: ReactNode;
  /** The actions, in the order of the bar; a phone leaves out those the menu holds. */
  actions: ReactNode;
  /** The last control of the bar; on a phone it stands beside the title. */
  menu?: ReactNode;
}) {
  const phone = !useMediaQuery(RAIL);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const bar = ref.current;
    if (bar === null || typeof ResizeObserver === "undefined") return undefined;
    const observer = new ResizeObserver(() => {
      bar.parentElement?.style.setProperty("--bar-height", `${String(bar.offsetHeight)}px`);
    });
    observer.observe(bar);
    return () => {
      observer.disconnect();
    };
  }, []);
  return (
    <div
      ref={ref}
      {...(headingId === undefined ? {} : { role: "group", "aria-labelledby": headingId })}
      className="-mx-gutter -mt-gutter flex flex-wrap content-center items-center gap-x-4 gap-y-1.5 border-b border-border-default bg-surface px-gutter pt-3 pb-4 md:sticky md:top-header md:z-10 md:min-h-bar md:gap-y-1.25 md:py-2 xl:flex-nowrap"
    >
      <div className="contents wrap-anywhere xl:flex xl:min-w-0 xl:flex-1 xl:flex-wrap xl:items-center xl:gap-x-3.5 xl:gap-y-1">
        {lead}
        <div className="flex min-h-control min-w-0 items-center gap-1 max-xl:flex-1 max-md:basis-full max-md:[&>h1]:flex-1 md:[&>h1]:line-clamp-2 [&>h1]:min-w-0">
          <ScreenHeading title={title} {...(headingId === undefined ? {} : { id: headingId })} />
          {phone ? menu : null}
        </div>
        {meta === undefined ? null : (
          <div className="order-last flex basis-full flex-wrap items-center gap-x-3 gap-y-1.5 xl:contents">
            {meta}
          </div>
        )}
      </div>
      <div
        data-dock=""
        className="flex shrink-0 items-center gap-2 max-md:fixed max-md:inset-x-0 max-md:bottom-0 max-md:z-10 max-md:h-dock max-md:gap-2.5 max-md:border-t max-md:border-border-default max-md:bg-surface max-md:px-gutter max-md:pb-1 max-xs:gap-2 max-xs:px-3.5 max-xs:[&_button]:px-2"
      >
        {actions}
        {phone ? null : menu}
      </div>
    </div>
  );
}

/**
 * The toolbar row under a screen's action bar: filters, a count and view switches, across the
 * full width of `main`, with a hairline below (admin-visual.md 6).
 */
export function ScreenToolbar({
  className,
  children,
}: {
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "-mx-gutter -mt-4 flex min-h-18 flex-wrap items-center gap-2.5 border-b border-border-default px-gutter py-[17px] max-md:py-3.5",
        className,
      )}
    >
      {children}
    </div>
  );
}

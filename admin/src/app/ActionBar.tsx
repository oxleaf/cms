import { clsx } from "clsx";
import type { HTMLAttributes, ReactNode } from "react";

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

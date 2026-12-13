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
        "-mx-6 -mt-6 flex min-h-[76px] flex-wrap items-center gap-x-3 gap-y-2 border-b border-border-default bg-surface px-6 py-4",
        sticky && "sticky top-12 z-10",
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
        "-mx-6 -mt-4 flex min-h-[52px] flex-wrap items-center gap-2.5 border-b border-border-default px-6 py-2.5",
        className,
      )}
    >
      {children}
    </div>
  );
}

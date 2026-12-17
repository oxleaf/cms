import { clsx } from "clsx";
import type { HTMLAttributes, ReactNode } from "react";

/**
 * A section of the Details aside: a heading in `sm` Medium muted, an optional action on its right,
 * and the content below, with a `border` hairline at the bottom (admin-visual.md 6). `headingId`
 * names the heading for a list inside that refers to it.
 */
export function DetailsSection({
  title,
  headingId,
  action,
  className,
  children,
  ...rest
}: HTMLAttributes<HTMLDivElement> & {
  title: string;
  headingId?: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div
      {...rest}
      className={clsx(
        "flex flex-col gap-3 border-b border-border-default px-6 pt-5 pb-[22px]",
        className,
      )}
    >
      <div className="flex min-h-[18px] items-center justify-between gap-2">
        <h2 id={headingId} className="text-sm font-medium text-muted">
          {title}
        </h2>
        {action}
      </div>
      {children}
    </div>
  );
}

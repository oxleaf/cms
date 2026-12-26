import { clsx } from "clsx";
import type { HTMLAttributes, ReactNode } from "react";

/** The box and the heading of a section of Details, for a section that is not a `DetailsSection`. */
export const DETAILS_SECTION =
  "flex flex-col gap-3.5 border-b border-border-default px-5.5 py-5 max-md:px-gutter";
export const DETAILS_HEADING = "text-base font-semibold text-text";

/**
 * A section of the Details aside: a heading in `base` SemiBold, an optional action on its right,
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
    <div {...rest} className={clsx(DETAILS_SECTION, className)}>
      <div className="flex min-h-5.5 items-center justify-between gap-2">
        <h2 id={headingId} className={DETAILS_HEADING}>
          {title}
        </h2>
        {action}
      </div>
      {children}
    </div>
  );
}

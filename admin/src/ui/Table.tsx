import { clsx } from "clsx";
import type { ReactNode, TdHTMLAttributes, ThHTMLAttributes } from "react";
import { VisuallyHidden } from "./VisuallyHidden";

/**
 * A native table with a visually hidden caption, on a white box with a hairline outline. List
 * panels have 40 px rows; `rows="resource"` gives the 48 px rows of resource tables
 * (admin-visual.md 3.7). Links in cells use the text colour, not the accent.
 */
export function Table({
  caption,
  rows = "list",
  children,
}: {
  caption: string;
  rows?: "list" | "resource";
  children: ReactNode;
}) {
  return (
    <table
      data-rows={rows}
      className="w-full border-collapse border border-border-default bg-surface text-base [&_td_a]:text-text [&_thead_th]:bg-bg"
    >
      <caption>
        <VisuallyHidden>{caption}</VisuallyHidden>
      </caption>
      {children}
    </table>
  );
}

/** A header cell. */
export function Th({ className, children, ...rest }: ThHTMLAttributes<HTMLTableCellElement>) {
  return (
    <th
      scope="col"
      className={clsx(
        "h-10 border-b border-border-default px-3 text-left text-sm font-medium text-muted",
        className,
      )}
      {...rest}
    >
      {children}
    </th>
  );
}

/** A body cell. */
export function Td({ className, children, ...rest }: TdHTMLAttributes<HTMLTableCellElement>) {
  return (
    <td
      className={clsx(
        "h-10 border-b border-border-default px-3 in-data-[rows=resource]:h-12",
        className,
      )}
      {...rest}
    >
      {children}
    </td>
  );
}

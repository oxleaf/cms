import { clsx } from "clsx";
import type { ReactNode, TdHTMLAttributes, ThHTMLAttributes } from "react";
import { VisuallyHidden } from "./VisuallyHidden";

/**
 * A native table with a visually hidden caption and 48 px rows. Links in cells use the text colour,
 * not the accent. It stands in a box with a hairline outline; `layout="list"` joins it to the
 * toolbar above and runs it to the sides of the screen, and on a phone makes a block of it, whose rows the caller lays out. CSS takes the
 * roles from a table that is not laid out as one, so its parts then name them (`role`).
 */
export function Table({
  caption,
  layout = "box",
  children,
}: {
  caption: string;
  layout?: "box" | "list";
  children: ReactNode;
}) {
  return (
    <table
      {...(layout === "list" ? { role: "table", "aria-label": caption } : {})}
      className={clsx(
        "border-collapse bg-surface text-base [&_td_a]:text-text [&_thead_th]:bg-bg",
        layout === "box"
          ? "w-full border border-border-default"
          : "-mx-gutter -mt-4 w-[calc(100%+2*var(--spacing-gutter))] max-md:mx-0 max-md:block max-md:w-full md:border-t md:border-border-default md:[&_:is(th,td):first-child]:pl-[calc(var(--spacing-gutter)+1rem)] md:[&_:is(th,td):last-child]:pr-[calc(var(--spacing-gutter)+1rem)]",
      )}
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
    <td className={clsx("h-12 border-b border-border-default px-3", className)} {...rest}>
      {children}
    </td>
  );
}

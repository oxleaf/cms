import { clsx } from "clsx";
import type { ReactNode, TdHTMLAttributes, ThHTMLAttributes } from "react";
import { VisuallyHidden } from "./VisuallyHidden";

/** A native table with a visually hidden caption. */
export function Table({ caption, children }: { caption: string; children: ReactNode }) {
  return (
    <table className="w-full border-collapse text-base">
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
        "h-9 border-b border-border-default px-3 text-left text-sm font-medium text-muted",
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
    <td className={clsx("h-9 border-b border-border-default px-3", className)} {...rest}>
      {children}
    </td>
  );
}

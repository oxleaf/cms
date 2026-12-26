import { ChevronRight } from "lucide-react";
import type { ReactNode } from "react";
import { Icon } from "./Icon";
import { Link } from "./Link";

/** One step of the breadcrumbs: a link, or text without `to`. */
export interface Crumb {
  label: string;
  to?: string;
}

/**
 * The breadcrumbs: a navigation landmark with an ordered list. The last item is the current
 * page and never a link.
 */
export function Breadcrumbs({
  label,
  items,
  icon,
}: {
  label: string;
  items: readonly Crumb[];
  /** A decorative icon before the first step. */
  icon?: ReactNode;
}) {
  return (
    <nav aria-label={label} className="flex min-w-0 items-center gap-2.5 text-muted">
      {items.length === 0 ? null : icon}
      <ol className="flex min-w-0 items-center gap-2.5 text-base text-muted">
        {items.map((item, index) => {
          const last = index === items.length - 1;
          return (
            <li
              key={`${String(index)}-${item.label}`}
              className="flex min-w-0 items-center gap-2.5"
            >
              {index > 0 ? <Icon icon={ChevronRight} name="chevron-right" /> : null}
              {last ? (
                <span aria-current="page" className="truncate font-medium text-text">
                  {item.label}
                </span>
              ) : item.to === undefined ? (
                <span className="truncate">{item.label}</span>
              ) : (
                <Link to={item.to} className="truncate leading-6 text-muted hover:text-text">
                  {item.label}
                </Link>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}

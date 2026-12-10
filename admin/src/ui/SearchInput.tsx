import { Search } from "lucide-react";
import type { InputHTMLAttributes } from "react";
import { Icon } from "./Icon";

/** A search field (`role="searchbox"`) whose accessible name is `label`. */
export function SearchInput({
  label,
  ...rest
}: { label: string } & Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "aria-label">) {
  return (
    <span className="relative inline-flex items-center">
      <span className="pointer-events-none absolute left-2.5 text-muted">
        <Icon icon={Search} name="search" />
      </span>
      <input
        type="search"
        aria-label={label}
        className="h-8 w-64 rounded-md border border-border-strong bg-surface pr-2.5 pl-8 text-base text-text placeholder:text-muted"
        {...rest}
      />
    </span>
  );
}

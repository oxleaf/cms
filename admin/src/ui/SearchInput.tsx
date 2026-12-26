import { Search } from "lucide-react";
import type { InputHTMLAttributes, Ref } from "react";
import { FIELD } from "./field";
import { Icon } from "./Icon";

/** A search field (`role="searchbox"`) whose accessible name is `label`. */
export function SearchInput({
  label,
  ref,
  placeholder,
  wide = false,
  ...rest
}: {
  label: string;
  ref?: Ref<HTMLInputElement>;
  /** Takes the room that is left in its row, as in the toolbar of a phone. */
  wide?: boolean;
} & Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "aria-label">) {
  return (
    <span className={`relative inline-flex items-center ${wide ? "min-w-0 flex-1" : ""}`}>
      <span className="pointer-events-none absolute left-3 text-muted">
        <Icon icon={Search} name="search" />
      </span>
      <input
        ref={ref}
        type="search"
        aria-label={label}
        placeholder={placeholder ?? label}
        className={`${FIELD} h-control pl-9 ${wide ? "w-full" : "w-70"}`}
        {...rest}
      />
    </span>
  );
}

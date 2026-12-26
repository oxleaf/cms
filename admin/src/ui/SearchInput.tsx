import { Search } from "lucide-react";
import type { InputHTMLAttributes, Ref } from "react";
import { FIELD } from "./field";
import { Icon } from "./Icon";

/** A search field (`role="searchbox"`) whose accessible name is `label`. */
export function SearchInput({
  label,
  ref,
  placeholder,
  ...rest
}: { label: string; ref?: Ref<HTMLInputElement> } & Omit<
  InputHTMLAttributes<HTMLInputElement>,
  "type" | "aria-label"
>) {
  return (
    <span className="relative inline-flex items-center">
      <span className="pointer-events-none absolute left-3 text-muted">
        <Icon icon={Search} name="search" />
      </span>
      <input
        ref={ref}
        type="search"
        aria-label={label}
        placeholder={placeholder ?? label}
        className={`${FIELD} h-control w-70 pl-9`}
        {...rest}
      />
    </span>
  );
}

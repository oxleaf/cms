import { clsx } from "clsx";
import { forwardRef, type ButtonHTMLAttributes } from "react";

/**
 * An on/off switch without its own label: a `button` with `role="switch"`, named by a `label`
 * element that points at its `id`. Space and Enter toggle it, as on every button.
 */
export const SwitchControl = forwardRef<
  HTMLButtonElement,
  Omit<ButtonHTMLAttributes<HTMLButtonElement>, "onChange" | "role" | "type"> & {
    checked: boolean;
    onCheckedChange: (checked: boolean) => void;
  }
>(function SwitchControl({ checked, onCheckedChange, className, onClick, ...rest }, ref) {
  return (
    <button
      ref={ref}
      type="button"
      role="switch"
      aria-checked={checked}
      onClick={(event) => {
        onClick?.(event);
        if (!event.defaultPrevented) onCheckedChange(!checked);
      }}
      className={clsx(
        // A 36 × 22 track inside a 24 px tall target (AC-A11Y-03).
        "group relative inline-flex h-6 w-9 shrink-0 items-center rounded-full disabled:opacity-50",
        className,
      )}
      {...rest}
    >
      <span
        aria-hidden="true"
        className="absolute inset-x-0 top-px h-[22px] rounded-full bg-border-strong transition-colors duration-(--duration-fast) group-aria-checked:bg-accent"
      />
      <span
        aria-hidden="true"
        className={clsx(
          "relative size-4 rounded-full bg-surface transition-transform duration-(--duration-fast)",
          checked ? "translate-x-[17px]" : "translate-x-[3px]",
        )}
      />
    </button>
  );
});

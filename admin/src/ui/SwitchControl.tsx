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
        "relative inline-flex h-6 w-10 shrink-0 items-center rounded-full border border-border-strong bg-surface-sunken transition-colors duration-(--duration-fast) aria-checked:bg-accent disabled:opacity-60",
        className,
      )}
      {...rest}
    >
      <span
        aria-hidden="true"
        className={clsx(
          "size-5 rounded-full bg-surface shadow-raised transition-transform duration-(--duration-fast)",
          checked ? "translate-x-4" : "translate-x-0.5",
        )}
      />
    </button>
  );
});

import { Toolbar as Base } from "@base-ui/react/toolbar";
import { clsx } from "clsx";
import { forwardRef, type ReactNode } from "react";

/**
 * A `toolbar` named `label` with roving focus: Tab enters it once, on the last focused button, and
 * ArrowLeft and ArrowRight move between its buttons.
 */
export function Toolbar({
  label,
  disabled,
  children,
}: {
  label: string;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <Base.Root
      aria-label={label}
      disabled={disabled}
      className="flex flex-wrap items-center gap-0.5 border-b border-border-default px-1 py-1"
    >
      {children}
    </Base.Root>
  );
}

/** A toggle button of a toolbar: `pressed` is its `aria-pressed`; it stays focusable when disabled. */
export const ToolbarToggle = forwardRef<
  HTMLButtonElement,
  {
    label: string;
    pressed: boolean;
    disabled?: boolean;
    onPress: () => void;
    children: ReactNode;
  }
>(function ToolbarToggle({ label, pressed, disabled, onPress, children }, ref) {
  return (
    <Base.Button
      ref={ref}
      aria-label={label}
      aria-pressed={pressed}
      disabled={disabled}
      focusableWhenDisabled
      onMouseDown={(event) => {
        // The editor keeps its selection: a press must not take focus from it first.
        event.preventDefault();
      }}
      onClick={onPress}
      className={clsx(
        "inline-flex size-8 items-center justify-center rounded-sm text-text hover:bg-surface-sunken data-disabled:text-muted",
        pressed ? "bg-accent-subtle" : null,
      )}
    >
      {children}
    </Base.Button>
  );
});

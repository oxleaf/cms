import { clsx } from "clsx";
import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";

export type ButtonVariant = "primary" | "secondary" | "danger" | "ghost";

/** A disabled button is flat and grey; a ghost button has no fill to lose, so it fades. */
const OFF =
  "disabled:border-transparent disabled:bg-surface-sunken disabled:text-muted disabled:shadow-none aria-disabled:border-transparent aria-disabled:bg-surface-sunken aria-disabled:text-muted aria-disabled:shadow-none";

const VARIANTS: Record<ButtonVariant, string> = {
  primary: `bg-accent text-on-accent shadow-button hover:bg-accent-hover border-transparent ${OFF}`,
  secondary: `bg-surface text-text border-border-strong hover:bg-surface-sunken ${OFF}`,
  danger: `bg-danger text-on-accent shadow-button border-transparent ${OFF}`,
  ghost:
    "bg-transparent text-body border-transparent hover:bg-surface-sunken disabled:opacity-50 aria-disabled:opacity-50",
};

/**
 * The classes of a button, for a menu's trigger that looks like one. Only the hover fades: a button
 * that becomes available has its full contrast at once.
 */
export function buttonClass(variant: ButtonVariant, className?: string): string {
  return clsx(
    "inline-flex h-control shrink-0 items-center justify-center gap-[7px] rounded-md border px-3 text-base font-medium whitespace-nowrap hover:transition-colors hover:duration-(--duration-fast) [&_svg]:shrink-0",
    VARIANTS[variant],
    className,
  );
}

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  /** While true the button is disabled and marked busy; the action's result ends it. */
  busy?: boolean;
  children: ReactNode;
}

/** A button. One coloured primary action per view; destructive actions use `danger`. */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "secondary", busy = false, type = "button", className, disabled, children, ...rest },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      disabled={disabled === true || busy}
      aria-busy={busy ? true : undefined}
      className={buttonClass(variant, className)}
      {...rest}
    >
      {children}
    </button>
  );
});

/** A button that shows only an icon; its accessible name is `label`. */
export const IconButton = forwardRef<
  HTMLButtonElement,
  Omit<ButtonProps, "children" | "aria-label"> & { label: string; children: ReactNode }
>(function IconButton({ label, variant = "ghost", className, children, ...rest }, ref) {
  return (
    <Button
      ref={ref}
      variant={variant}
      aria-label={label}
      className={clsx("w-control px-0!", className)}
      {...rest}
    >
      {children}
    </Button>
  );
});

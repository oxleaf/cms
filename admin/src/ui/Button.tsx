import { clsx } from "clsx";
import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";

export type ButtonVariant = "primary" | "secondary" | "danger" | "ghost";

const VARIANTS: Record<ButtonVariant, string> = {
  primary: "bg-accent text-on-accent shadow-button hover:bg-accent-hover border-transparent",
  secondary: "bg-surface text-text border-border-strong hover:bg-surface-sunken",
  danger: "bg-danger text-on-accent shadow-button border-transparent",
  ghost: "bg-transparent text-text border-transparent hover:bg-surface-sunken",
};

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
      className={clsx(
        "inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-md border px-3 text-base font-medium whitespace-nowrap transition-colors duration-(--duration-fast) disabled:opacity-50 [&_svg]:shrink-0",
        VARIANTS[variant],
        className,
      )}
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
      className={clsx("w-8 px-0!", className)}
      {...rest}
    >
      {children}
    </Button>
  );
});

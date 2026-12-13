import { Switch as Base } from "@base-ui/react/switch";
import type { ReactNode } from "react";

/** An on/off switch with its label. */
export function Switch({
  checked,
  onCheckedChange,
  disabled,
  children,
}: {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <label className="inline-flex items-center gap-2 text-base text-text">
      <Base.Root
        checked={checked}
        onCheckedChange={(next) => {
          onCheckedChange(next);
        }}
        disabled={disabled}
        // A 36 × 20 track inside a 24 px tall target (AC-A11Y-03).
        className="group relative inline-flex h-6 w-9 items-center rounded-full"
      >
        <span
          aria-hidden="true"
          className="absolute inset-x-0 top-0.5 h-5 rounded-full border border-border-strong bg-surface-sunken transition-colors duration-(--duration-fast) group-data-checked:border-accent group-data-checked:bg-accent"
        />
        <Base.Thumb className="relative size-3.5 translate-x-[3px] rounded-full bg-surface shadow-raised transition-transform duration-(--duration-fast) data-checked:translate-x-[19px]" />
      </Base.Root>
      {children}
    </label>
  );
}

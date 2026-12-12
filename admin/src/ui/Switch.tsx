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
        className="relative inline-flex h-6 w-10 items-center rounded-full border border-border-strong bg-surface-sunken data-checked:bg-accent"
      >
        <Base.Thumb className="size-5 translate-x-0.5 rounded-full bg-surface shadow-raised transition-transform duration-(--duration-fast) data-checked:translate-x-4" />
      </Base.Root>
      {children}
    </label>
  );
}

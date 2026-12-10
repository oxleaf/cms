import { Checkbox as Base } from "@base-ui/react/checkbox";
import { Check } from "lucide-react";
import type { ReactNode } from "react";
import { Icon } from "./Icon";

/** A checkbox with its label. */
export function Checkbox({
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
        className="flex size-4 items-center justify-center rounded-sm border border-border-strong bg-surface data-checked:border-accent data-checked:bg-accent data-checked:text-on-accent"
      >
        <Base.Indicator>
          <Icon icon={Check} name="check" />
        </Base.Indicator>
      </Base.Root>
      {children}
    </label>
  );
}

import { Select as Base } from "@base-ui/react/select";
import { clsx } from "clsx";
import { Check, ChevronDown } from "lucide-react";
import { Icon } from "./Icon";

export interface SelectControlOption {
  value: string;
  label: string;
}

/**
 * A select without its own label: a `combobox` button with a `listbox` of options, named by the
 * element `labelledBy` points at. `value` `null` shows `placeholder`, or the label of `empty`: an
 * empty first option that chooses no value.
 */
export function SelectControl({
  id,
  labelledBy,
  describedBy,
  invalid,
  required,
  value,
  options,
  placeholder,
  empty,
  onValueChange,
  onBlur,
  disabled,
}: {
  id: string;
  labelledBy: string;
  describedBy?: string;
  invalid?: boolean;
  required?: boolean;
  value: string | null;
  options: readonly SelectControlOption[];
  placeholder?: string;
  /** An empty first option with this label; choosing it calls `onChoose`. */
  empty?: { label: string; onChoose: () => void };
  onValueChange: (value: string) => void;
  onBlur?: () => void;
  disabled?: boolean;
}) {
  const selected = options.find((option) => option.value === value);
  const items: readonly { value: string | null; label: string }[] =
    empty === undefined ? options : [{ value: null, label: empty.label }, ...options];
  return (
    <Base.Root
      items={items}
      value={value}
      disabled={disabled}
      onValueChange={(next) => {
        if (next === null) {
          empty?.onChoose();
          return;
        }
        const option = options.find((candidate) => candidate.value === next);
        if (option !== undefined) onValueChange(option.value);
      }}
    >
      <Base.Trigger
        id={id}
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        aria-invalid={invalid === true ? true : undefined}
        aria-required={required === true ? true : undefined}
        onBlur={onBlur}
        className="flex h-8 w-full max-w-sm items-center justify-between gap-3 rounded-md border border-border-strong bg-surface px-2.5 text-base text-text aria-invalid:border-danger data-disabled:bg-surface-sunken"
      >
        <span
          className={clsx("min-w-0 truncate text-left", selected === undefined && "text-muted")}
        >
          {selected?.label ?? (value === null ? empty?.label : undefined) ?? placeholder ?? ""}
        </span>
        <Base.Icon>
          <Icon icon={ChevronDown} name="chevron-down" />
        </Base.Icon>
      </Base.Trigger>
      <Base.Portal>
        <Base.Positioner sideOffset={4} className="z-50">
          <Base.Popup className="min-w-(--anchor-width) rounded-lg border border-border-default bg-surface-raised py-1 text-text shadow-overlay">
            <Base.List>
              {items.map((option) => (
                <Base.Item
                  key={option.value === null ? "empty" : `option-${option.value}`}
                  value={option.value}
                  className="grid cursor-default grid-cols-[1rem_1fr] items-center gap-2 px-2.5 py-1.5 text-base data-highlighted:bg-accent-subtle"
                >
                  <Base.ItemIndicator>
                    <Icon icon={Check} name="check" />
                  </Base.ItemIndicator>
                  <Base.ItemText className="col-start-2">{option.label}</Base.ItemText>
                </Base.Item>
              ))}
            </Base.List>
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}

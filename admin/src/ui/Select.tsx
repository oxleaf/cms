import { Select as Base } from "@base-ui/react/select";
import { clsx } from "clsx";
import { Check, ChevronDown } from "lucide-react";
import { FIELD } from "./field";
import { Icon } from "./Icon";

export interface SelectOption<V extends string> {
  value: V;
  label: string;
}

/** A labelled select over a short list of options. */
export function Select<V extends string>({
  label,
  value,
  options,
  onValueChange,
  disabled,
  hideLabel = false,
}: {
  label: string;
  value: V;
  options: readonly SelectOption<V>[];
  onValueChange: (value: V) => void;
  disabled?: boolean;
  /** Keeps the label for assistive technology only, as in a toolbar of filters. */
  hideLabel?: boolean;
}) {
  return (
    <Base.Root
      items={options}
      value={value}
      disabled={disabled}
      onValueChange={(next) => {
        const option = options.find((candidate) => candidate.value === next);
        if (option !== undefined) onValueChange(option.value);
      }}
    >
      <div className="flex flex-col gap-[7px]">
        <Base.Label className={hideLabel ? "sr-only" : "text-base font-medium text-text"}>
          {label}
        </Base.Label>
        <Base.Trigger
          className={clsx(
            FIELD,
            "flex min-w-48 items-center justify-between gap-3",
            // Without its label it stands in a toolbar, at the height of the buttons beside it.
            hideLabel ? "h-control" : "h-field",
          )}
        >
          <Base.Value />
          <Base.Icon className="text-muted">
            <Icon icon={ChevronDown} name="chevron-down" />
          </Base.Icon>
        </Base.Trigger>
      </div>
      <Base.Portal>
        <Base.Positioner sideOffset={4} className="z-50">
          <Base.Popup className="min-w-(--anchor-width) border border-border-default bg-surface-raised p-[5px] text-text shadow-overlay">
            <Base.List>
              {options.map((option) => (
                <Base.Item
                  key={option.value}
                  value={option.value}
                  className="grid cursor-default grid-cols-[1rem_1fr] min-h-control items-center gap-2 rounded-sm px-2.5 py-1.5 text-base data-highlighted:bg-surface-sunken"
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

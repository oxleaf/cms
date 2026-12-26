import { Radio } from "@base-ui/react/radio";
import { RadioGroup as Base } from "@base-ui/react/radio-group";
import { clsx } from "clsx";
import type { LucideIcon } from "lucide-react";
import { useId } from "react";
import { Icon } from "./Icon";

export interface RadioOption<V extends string> {
  value: V;
  label: string;
  /** Stands for the label in a segmented control, where the label is a tooltip. */
  icon?: LucideIcon;
}

/**
 * A labelled group of radio buttons; the group's accessible name is `label`. `segmented` draws the
 * options as one segmented control with the label hidden (the command palette's scope).
 */
export function RadioGroup<V extends string>({
  label,
  value,
  options,
  onValueChange,
  disabled,
  variant = "default",
}: {
  label: string;
  value: V;
  options: readonly RadioOption<V>[];
  onValueChange: (value: V) => void;
  disabled?: boolean;
  variant?: "default" | "segmented";
}) {
  const labelId = useId();
  const segmented = variant === "segmented";
  return (
    <div className={segmented ? "inline-flex shrink-0" : "flex flex-col gap-[7px]"}>
      <span id={labelId} className={segmented ? "sr-only" : "text-base font-medium text-text"}>
        {label}
      </span>
      <Base
        aria-labelledby={labelId}
        value={value}
        disabled={disabled}
        onValueChange={(next) => {
          const option = options.find((candidate) => candidate.value === next);
          if (option !== undefined) onValueChange(option.value);
        }}
        className={
          segmented
            ? "inline-flex gap-px rounded-md bg-surface-sunken p-[3px]"
            : "flex flex-wrap gap-4"
        }
      >
        {options.map((option) =>
          segmented ? (
            <Radio.Root
              key={option.value}
              value={option.value}
              title={option.icon === undefined ? undefined : option.label}
              className={clsx(
                "inline-flex items-center justify-center h-[calc(var(--spacing-control)-7px)] rounded-sm px-[11px] text-sm whitespace-nowrap text-muted hover:text-text",
                "data-checked:bg-surface data-checked:font-medium data-checked:text-text",
              )}
            >
              {option.icon === undefined ? (
                option.label
              ) : (
                <>
                  <Icon icon={option.icon} name="option" />
                  <span className="sr-only">{option.label}</span>
                </>
              )}
            </Radio.Root>
          ) : (
            <label
              key={option.value}
              className="inline-flex items-center gap-2 text-base text-text"
            >
              <Radio.Root
                value={option.value}
                className="flex size-[17px] items-center justify-center rounded-full border border-border-strong bg-surface data-checked:border-accent"
              >
                <Radio.Indicator className="size-2 rounded-full bg-accent data-unchecked:hidden" />
              </Radio.Root>
              {option.label}
            </label>
          ),
        )}
      </Base>
    </div>
  );
}

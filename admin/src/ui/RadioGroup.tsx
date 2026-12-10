import { Radio } from "@base-ui/react/radio";
import { RadioGroup as Base } from "@base-ui/react/radio-group";
import { useId } from "react";

export interface RadioOption<V extends string> {
  value: V;
  label: string;
}

/** A labelled group of radio buttons; the group's accessible name is `label`. */
export function RadioGroup<V extends string>({
  label,
  value,
  options,
  onValueChange,
  disabled,
}: {
  label: string;
  value: V;
  options: readonly RadioOption<V>[];
  onValueChange: (value: V) => void;
  disabled?: boolean;
}) {
  const labelId = useId();
  return (
    <div className="flex flex-col gap-1">
      <span id={labelId} className="text-base font-medium text-text">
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
        className="flex flex-wrap gap-4"
      >
        {options.map((option) => (
          <label key={option.value} className="inline-flex items-center gap-2 text-base text-text">
            <Radio.Root
              value={option.value}
              className="flex size-4 items-center justify-center rounded-full border border-border-strong bg-surface data-checked:border-accent"
            >
              <Radio.Indicator className="size-2 rounded-full bg-accent data-unchecked:hidden" />
            </Radio.Root>
            {option.label}
          </label>
        ))}
      </Base>
    </div>
  );
}

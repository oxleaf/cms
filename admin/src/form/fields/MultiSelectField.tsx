import { pickLabel, useLanguage } from "../../i18n";
import { Checkbox } from "../../ui/Checkbox";
import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

interface Option {
  value: string;
  label: { en: string } & Partial<Record<string, string>>;
}

/** Multi-select: one checkbox per option; writes the chosen values in the declared order. */
export function MultiSelectField(props: FieldProps) {
  useRenderProbe(props.name, "MultiSelectField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const language = useLanguage();
  const options = (props.field.options["options"] as readonly Option[] | undefined) ?? [];
  const chosen = Array.isArray(value) ? (value as readonly unknown[]) : [];
  return (
    <div
      id={props.id}
      className="flex flex-col gap-1.5"
      onBlur={() => {
        control.onBlur();
      }}
    >
      {options.map((option) => (
        <Checkbox
          key={option.value}
          checked={chosen.includes(option.value)}
          disabled={control.disabled}
          onCheckedChange={(checked) => {
            const next = options
              .map((candidate) => candidate.value)
              .filter((candidate) =>
                candidate === option.value ? checked : chosen.includes(candidate),
              );
            setValue(next);
          }}
        >
          {pickLabel(option.label, language)}
        </Checkbox>
      ))}
    </div>
  );
}

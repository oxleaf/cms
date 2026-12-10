import { pickLabel, useLanguage } from "../../i18n";
import { SelectControl } from "../../ui/SelectControl";
import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

interface Option {
  value: string;
  label: { en: string } & Partial<Record<string, string>>;
}

/** Select: writes the chosen option's value. A required select has no empty option. */
export function SelectField(props: FieldProps) {
  useRenderProbe(props.name, "SelectField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const language = useLanguage();
  const options = ((props.field.options["options"] as readonly Option[] | undefined) ?? []).map(
    (option) => ({
      value: option.value,
      label: pickLabel(option.label, language),
    }),
  );
  return (
    <SelectControl
      id={control.id}
      labelledBy={`${props.id}-label`}
      {...(control["aria-describedby"] === undefined
        ? {}
        : { describedBy: control["aria-describedby"] })}
      invalid={control["aria-invalid"] === true}
      required={control["aria-required"] === true}
      value={typeof value === "string" ? value : null}
      options={options}
      onValueChange={setValue}
      onBlur={control.onBlur}
      disabled={control.disabled}
    />
  );
}

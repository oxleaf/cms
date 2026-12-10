import { useState } from "react";
import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";
import { INPUT } from "./styles";

function display(value: unknown): string {
  return typeof value === "number" && Number.isFinite(value) ? String(value) : "";
}

/**
 * Number: a JSON number, or the empty value for an empty input. Input the browser cannot read as a
 * number stays in the input and is written as a value that is no number, so the range problem shows.
 */
export function NumberField(props: FieldProps) {
  useRenderProbe(props.name, "NumberField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  // What the user typed, while it is being typed; else the value's own text.
  const [draft, setDraft] = useState<string | null>(null);
  const text = draft ?? display(value);
  const nullable = props.field.options["nullable"] === true;
  return (
    <input
      {...control}
      type="number"
      inputMode="decimal"
      value={text}
      onChange={(event) => {
        const input = event.target;
        setDraft(input.value);
        if (input.value === "")
          setValue(input.validity.badInput ? Number.NaN : nullable ? null : Number.NaN);
        else setValue(input.valueAsNumber);
      }}
      onBlur={(event) => {
        setDraft(null);
        control.onBlur(event);
      }}
      className={`${INPUT} max-w-40`}
    />
  );
}

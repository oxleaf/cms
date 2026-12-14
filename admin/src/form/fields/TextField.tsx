import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";
import { INPUT, TEXTAREA } from "./styles";

/** Text, single or multiline: the string as typed, not trimmed. */
export function TextField(props: FieldProps) {
  useRenderProbe(props.name, "TextField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const text = typeof value === "string" ? value : "";
  if (props.field.options["multiline"] === true) {
    const monospace = props.field.options["monospace"] === true;
    return (
      <textarea
        {...control}
        value={text}
        onChange={(event) => {
          setValue(event.target.value);
        }}
        spellCheck={monospace ? false : undefined}
        className={monospace ? TEXTAREA + " font-mono" : TEXTAREA}
      />
    );
  }
  return (
    <input
      {...control}
      type="text"
      value={text}
      onChange={(event) => {
        setValue(event.target.value);
      }}
      className={INPUT}
    />
  );
}

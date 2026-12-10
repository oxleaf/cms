import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";
import { INPUT } from "./styles";

/** Email: the string as typed; the empty input is the empty value. */
export function EmailField(props: FieldProps) {
  useRenderProbe(props.name, "EmailField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  return (
    <input
      {...control}
      type="email"
      value={typeof value === "string" ? value : ""}
      onChange={(event) => {
        setValue(event.target.value === "" ? null : event.target.value);
      }}
      className={INPUT}
    />
  );
}

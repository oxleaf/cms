import { SwitchControl } from "../../ui/SwitchControl";
import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

/** Boolean: a switch named by the field's label; writes `true` or `false`. */
export function BooleanField(props: FieldProps) {
  useRenderProbe(props.name, "BooleanField");
  const { value, setValue } = useFieldValue(props);
  const { "aria-required": _required, ...control } = useControlProps(props);
  return (
    <SwitchControl
      {...control}
      checked={value === true}
      onCheckedChange={(checked) => {
        setValue(checked);
      }}
    />
  );
}

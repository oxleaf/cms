import { useMemo } from "react";
import { useControlProps, useFieldValue, useRenderProbe } from "../Field";
import { LinkEditor } from "../references/LinkEditor";
import type { FieldProps } from "../registry";
import { LINK_TYPES } from "../validation/link";

/**
 * Link: a radio group "Link type" with the input of each allowed type ("Choose page" opens the
 * picker over every routable leaf of the site group) and "Link text", unless the field's option
 * `with_text` is false. Switching the type keeps the
 * other types' inputs until the form unmounts; only the selected type's link is stored, and a link
 * without a target is `null`.
 */
export function LinkField(props: FieldProps) {
  useRenderProbe(props.name, "LinkField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const option = props.field.options["link_types"];
  const types = useMemo(
    () =>
      Array.isArray(option)
        ? (option as unknown[]).filter((type): type is string => typeof type === "string")
        : LINK_TYPES,
    [option],
  );
  return (
    <LinkEditor
      id={props.id}
      types={types}
      value={value}
      onChange={setValue}
      withText={props.field.options["with_text"] !== false}
      targetOnly={props.field.options["with_text"] === false}
      disabled={control.disabled}
      onBlur={() => {
        control.onBlur();
      }}
      {...(control["aria-describedby"] === undefined
        ? {}
        : { describedBy: control["aria-describedby"] })}
      invalid={control["aria-invalid"] === true}
    />
  );
}

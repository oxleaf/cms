import { useControlProps, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import { toFormName } from "../paths";
import { EmbedEditor } from "../references/EmbedEditor";
import type { FieldProps } from "../registry";

/**
 * Embed: a video from its link, with its title, caption and image. A link that names no video is
 * kept as it was typed, with its problem; an empty one is no video.
 */
export function EmbedField(props: FieldProps) {
  useRenderProbe(props.name, "EmbedField");
  const { value } = useFieldValue(props);
  const control = useControlProps(props);
  const { form } = useFormContext();
  // The details of a video arrive after the render that asked for them: the field is found by its
  // stable path then, and an answer for a field that is gone is dropped.
  const fieldPath = props.path;
  const update = (change: (current: unknown) => unknown) => {
    const name = toFormName(fieldPath, form.values);
    if (name === null) return;
    const current = form.getValue(name);
    const next = change(current);
    if (next !== current) form.setValue(name, next);
  };
  return (
    <EmbedEditor
      id={props.id}
      value={value}
      update={update}
      disabled={control.disabled}
      onBlur={() => {
        control.onBlur();
      }}
      describedBy={control["aria-describedby"]}
      invalid={control["aria-invalid"] === true}
    />
  );
}

import { groupOf, stringOption } from "../../data/schema";
import { Field, useFormContext, useRenderProbe } from "../Field";
import { childPath } from "../paths";
import type { FieldProps } from "../registry";

/** Embedded struct: its fields, inside the field's `fieldset`. */
export function StructField(props: FieldProps) {
  useRenderProbe(props.name, "StructField");
  const { form } = useFormContext();
  const group = groupOf(form.schema, stringOption(props.field, "group"));
  return (
    <div id={props.id} className="flex flex-col gap-4 border-l-2 border-border-default pl-4">
      {(group?.fields ?? []).map((field) => (
        <Field
          key={field.handle}
          field={field}
          name={`${props.name}.${field.handle}`}
          path={childPath(props.path, { field: field.handle })}
        />
      ))}
    </div>
  );
}

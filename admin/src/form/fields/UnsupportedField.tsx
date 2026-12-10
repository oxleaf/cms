import { t } from "../../i18n";
import { useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

/** A field type this admin does not know (a newer server): no control, the value untouched. */
export function UnsupportedField(props: FieldProps) {
  const { id } = props;
  useRenderProbe(props.name, "UnsupportedField");
  return (
    <p id={id} data-unsupported="true" className="text-base text-muted">
      {t("field.unsupported")}
    </p>
  );
}

import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { useControlProps, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

/**
 * Asset: the chosen assets as cards with thumbnail and file name, from the form's reference store;
 * "Missing item" for an asset that no longer exists. Writes asset identifiers in list order.
 */
export function AssetField(props: FieldProps) {
  useRenderProbe(props.name, "AssetField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const { form } = useFormContext();
  const multiple = props.field.options["multiple"] === true;
  const ids = (
    Array.isArray(value) ? value : value === null || value === undefined ? [] : [value]
  ).filter((id): id is string => typeof id === "string");
  if (ids.length === 0) {
    return (
      <p id={props.id} tabIndex={-1} className="text-base text-muted">
        {t("field.noValue")}
      </p>
    );
  }
  return (
    <ul id={props.id} tabIndex={-1} className="flex flex-wrap gap-3">
      {ids.map((id) => {
        const summary = form.refs.assets.get(id);
        const thumbnail = typeof summary?.thumbnail_url === "string" ? summary.thumbnail_url : null;
        return (
          <li
            key={id}
            className="flex w-40 flex-col gap-1 rounded-md border border-border-default p-2"
          >
            {thumbnail === null ? null : (
              <img
                src={thumbnail}
                alt={typeof summary?.alt === "string" ? summary.alt : ""}
                className="h-24 w-full rounded-sm object-cover"
              />
            )}
            <span className="truncate text-sm text-text">
              {summary === null ? t("relation.missing") : (summary?.filename ?? id)}
            </span>
            {control.disabled ? null : (
              <Button
                variant="ghost"
                onClick={() => {
                  setValue(multiple ? ids.filter((candidate) => candidate !== id) : null);
                }}
              >
                {t("blocks.remove")}
              </Button>
            )}
          </li>
        );
      })}
    </ul>
  );
}

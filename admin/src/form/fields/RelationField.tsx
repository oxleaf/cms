import { contentTypeOf } from "../../data/schema";
import { pickLabel, t, useLanguage } from "../../i18n";
import { Button } from "../../ui/Button";
import { StatusBadge, type Status } from "../../ui/StatusBadge";
import { useControlProps, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

/**
 * Relation: the chosen leaves as rows with title, content type, path and status, from the form's
 * reference store; "Missing item" for a leaf that no longer exists. Writes leaf identifiers in list
 * order.
 */
export function RelationField(props: FieldProps) {
  useRenderProbe(props.name, "RelationField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const { form } = useFormContext();
  const language = useLanguage();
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
    <ul id={props.id} tabIndex={-1} className="flex flex-col gap-2">
      {ids.map((id) => {
        const summary = form.refs.leaves.get(id);
        const type = contentTypeOf(form.schema, summary?.content_type);
        return (
          <li
            key={id}
            className="flex items-center gap-3 rounded-md border border-border-default px-3 py-2"
          >
            <div className="flex min-w-0 flex-1 flex-col">
              {summary === null || summary === undefined ? (
                <span className="text-base text-text">
                  {summary === null ? t("relation.missing") : id}
                </span>
              ) : (
                <>
                  <span className="text-base text-text">{summary.title}</span>
                  <span className="text-sm text-muted">
                    {[type === null ? null : pickLabel(type.label, language), summary.path]
                      .filter((part) => typeof part === "string" && part !== "")
                      .join(" · ")}
                  </span>
                </>
              )}
            </div>
            {typeof summary?.status === "string" ? (
              <StatusBadge status={summary.status as Status} />
            ) : null}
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

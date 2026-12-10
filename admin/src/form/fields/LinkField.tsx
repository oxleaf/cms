import { t } from "../../i18n";
import { useFieldValue, useFormContext, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";

type LinkValue = {
  type?: unknown;
  leaf?: unknown;
  url?: unknown;
  email?: unknown;
  phone?: unknown;
  text?: unknown;
};

const TYPE_KEYS = {
  page: "link.type.page",
  url: "link.type.url",
  email: "link.type.email",
  phone: "link.type.phone",
} as const;

/** Link: the link's type, its target and its text. Only the selected type's value is stored. */
export function LinkField(props: FieldProps) {
  useRenderProbe(props.name, "LinkField");
  const { value } = useFieldValue(props);
  const { form } = useFormContext();
  const link = typeof value === "object" && value !== null ? (value as LinkValue) : null;
  if (link === null || typeof link.type !== "string" || !(link.type in TYPE_KEYS)) {
    return (
      <p id={props.id} tabIndex={-1} className="text-base text-muted">
        {t("field.noValue")}
      </p>
    );
  }
  const type = link.type as keyof typeof TYPE_KEYS;
  let target = "";
  if (type === "page" && typeof link.leaf === "string") {
    const summary = form.refs.leaves.get(link.leaf);
    target =
      summary === null
        ? t("relation.missing")
        : [summary?.title ?? link.leaf, summary?.path]
            .filter((part) => typeof part === "string" && part !== "")
            .join(" · ");
  } else {
    const raw = link[type === "page" ? "leaf" : type];
    target = typeof raw === "string" ? raw : "";
  }
  return (
    <p id={props.id} tabIndex={-1} className="flex flex-wrap gap-2 text-base text-text">
      <span className="text-muted">{t(TYPE_KEYS[type])}</span>
      <span>{target}</span>
      {typeof link.text === "string" && link.text !== "" ? (
        <span className="text-muted">{link.text}</span>
      ) : null}
    </p>
  );
}

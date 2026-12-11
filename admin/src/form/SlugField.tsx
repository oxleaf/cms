import { useSelector } from "@tanstack/react-form";
import { AlertCircle } from "lucide-react";
import { t, tMessage } from "../i18n";
import { Icon } from "../ui/Icon";
import { argsOf, controlId } from "./Field";
import { isVisible, useFormState, type LeafForm } from "./model";
import { isSlugPath } from "./paths";
import { SLUG_PATH } from "./types";
import { INPUT } from "./fields/styles";

/** The slug of a routable leaf on this site, with its problems and the resulting path. */
export function SlugField({
  form,
  parentPath,
  disabled,
  idPrefix = "",
}: {
  form: LeafForm;
  /** Prefixes the input's id, when a second form shares the page. */
  idPrefix?: string;
  /** The path of the parent on this site, for the resulting path; `null` hides it. */
  parentPath: string | null;
  disabled: boolean;
}) {
  const id = controlId(SLUG_PATH, idPrefix);
  const slug = useSelector(form.api.store, (state) => state.values.slug);
  const messages = useFormState(form, (state) =>
    state.problems
      .filter((problem) => isSlugPath(problem.path) && isVisible(state, problem))
      .map((problem) => tMessage(problem.key, argsOf(problem, form.schema)))
      .join("\u0000"),
  );
  const errors = messages === "" ? [] : messages.split("\u0000");
  const path = parentPath === null ? null : `${parentPath === "/" ? "" : parentPath}/${slug}`;
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-base font-medium text-text">
        {t("leaf.slug")}
      </label>
      <input
        id={id}
        type="text"
        value={slug}
        disabled={disabled}
        aria-invalid={errors.length > 0 ? true : undefined}
        aria-describedby={errors.length > 0 ? `${id}-error` : undefined}
        onChange={(event) => {
          form.setSlug(event.target.value);
        }}
        onBlur={() => {
          form.blur(SLUG_PATH);
        }}
        className={INPUT}
      />
      {errors.length === 0 ? null : (
        <div id={`${id}-error`}>
          {errors.map((message) => (
            <p key={message} className="flex items-center gap-1 text-sm text-danger">
              <Icon icon={AlertCircle} name="alert-circle" />
              {message}
            </p>
          ))}
        </div>
      )}
      {path === null ? null : <p className="text-sm text-muted">{path}</p>}
    </div>
  );
}

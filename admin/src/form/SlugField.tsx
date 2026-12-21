import { useSelector } from "@tanstack/react-form";
import { AlertCircle } from "lucide-react";
import type { ReactNode } from "react";
import { t, tMessage } from "../i18n";
import { Icon } from "../ui/Icon";
import { argsOf, controlId } from "./Field";
import { isVisible, useFormState, type LeafForm } from "./model";
import { isSlugPath } from "./paths";
import { SLUG_PATH } from "./types";
import { INPUT } from "./fields/styles";

/**
 * The slug of a routable leaf on this site, with its problems and the resulting path; `action`
 * sits at the end of the path's row.
 */
export function SlugField({
  form,
  parentPath,
  disabled,
  idPrefix = "",
  action,
  clash,
}: {
  form: LeafForm;
  /** Prefixes the input's id, when a second form shares the page. */
  idPrefix?: string;
  /** The path of the parent on this site, for the resulting path; `null` hides it. */
  parentPath: string | null;
  disabled: boolean;
  action?: ReactNode;
  clash?: { slug: string; route: string } | undefined;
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
  const warning = clash?.slug === slug ? clash.route : null;
  const describedBy = [errors.length > 0 && `${id}-error`, warning && `${id}-route`]
    .filter(Boolean)
    .join(" ");
  const path = parentPath === null ? null : `${parentPath === "/" ? "" : parentPath}/${slug}`;
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-base font-medium text-text">
        {t("leaf.slug")}
      </label>
      <input
        id={id}
        type="text"
        value={slug}
        disabled={disabled}
        aria-invalid={errors.length > 0 ? true : undefined}
        aria-describedby={describedBy || undefined}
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
      {warning === null ? null : (
        <p id={`${id}-route`} role="status" className="text-sm text-warning">
          {t("leaf.routeClash", { route: warning })}
        </p>
      )}
      {path === null && action === undefined ? null : (
        <div className="mt-1.5 flex min-h-6 items-center gap-1.5">
          {path === null ? null : <p className="min-w-0 text-sm break-all text-muted">{path}</p>}
          {action === undefined ? null : <span className="ml-auto shrink-0">{action}</span>}
        </div>
      )}
    </div>
  );
}

import { clsx } from "clsx";
import { forwardRef, useId, type InputHTMLAttributes, type TextareaHTMLAttributes } from "react";
import { FIELD } from "./field";
import { FieldError } from "./FieldError";

interface FieldTexts {
  /** The visible label, above the control. */
  label: string;
  /** Help text below the label. */
  description?: string;
  /** The problem of the field: shown below it, linked with `aria-describedby`, and `aria-invalid`. */
  error?: string | null;
}

/** The label, the control and its texts, wired for assistive technology. */
function Field({
  id,
  label,
  description,
  error,
  children,
}: FieldTexts & { id: string; children: (described: string | undefined) => React.ReactNode }) {
  const descriptionId = description === undefined ? undefined : `${id}-description`;
  const errorId = error === undefined || error === null ? undefined : `${id}-error`;
  const described = [descriptionId, errorId].filter(Boolean).join(" ") || undefined;
  return (
    <div className="flex flex-col gap-[7px]">
      <label htmlFor={id} className="text-base font-medium text-text">
        {label}
      </label>
      {description === undefined ? null : (
        <p id={descriptionId} className="text-sm text-muted">
          {description}
        </p>
      )}
      {children(described)}
      {errorId === undefined ? null : <FieldError id={errorId}>{error}</FieldError>}
    </div>
  );
}

/** A labelled single-line input. */
export const TextInput = forwardRef<
  HTMLInputElement,
  FieldTexts & Omit<InputHTMLAttributes<HTMLInputElement>, "id">
>(function TextInput({ label, description, error, className, ...rest }, ref) {
  const id = useId();
  const invalid = error !== undefined && error !== null;
  return (
    <Field id={id} label={label} description={description} error={error}>
      {(described) => (
        <input
          ref={ref}
          id={id}
          aria-describedby={described}
          aria-invalid={invalid ? true : undefined}
          className={clsx(FIELD, "h-field w-full", className)}
          {...rest}
        />
      )}
    </Field>
  );
});

/** A labelled multi-line input. */
export const Textarea = forwardRef<
  HTMLTextAreaElement,
  FieldTexts & Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "id">
>(function Textarea({ label, description, error, className, ...rest }, ref) {
  const id = useId();
  const invalid = error !== undefined && error !== null;
  return (
    <Field id={id} label={label} description={description} error={error}>
      {(described) => (
        <textarea
          ref={ref}
          id={id}
          aria-describedby={described}
          aria-invalid={invalid ? true : undefined}
          className={clsx(FIELD, "min-h-20 w-full py-2.5", className)}
          {...rest}
        />
      )}
    </Field>
  );
});

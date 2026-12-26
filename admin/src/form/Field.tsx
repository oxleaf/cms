// `<Field>`: the one caller of the field registry. It renders the shell around a field's control:
// the label, the "*" of a required field (and a hidden "Required" where the control cannot carry
// `aria-required`), the "Shared" badge with its help text, the schema's help text, the length
// counter, the visible problems, and the `aria-*` wiring of the control.

import { useSelector } from "@tanstack/react-form";
import { clsx } from "clsx";
import { AlertCircle } from "lucide-react";
import {
  createContext,
  memo,
  useCallback,
  useContext,
  useMemo,
  type FocusEvent,
  type ReactNode,
} from "react";
import type { FieldDescription, SchemaDescription } from "../data/schema";
import { pickLabel, t, tMessage, useLanguage } from "../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { VisuallyHidden } from "../ui/VisuallyHidden";
import { followMark, type FollowContext } from "./follow";
import { isVisible, useFormState, valueAt, type LeafForm } from "./model";
import { messageArgs } from "./messages";
import { formatFieldPath, parseFieldPath } from "./paths";
import { codePoints } from "./validation/rules";
import { fieldRegistry, type FieldProps } from "./registry";
import { UnsupportedField } from "./fields/UnsupportedField";
import type { FieldPath, Problem } from "./types";

/** What every field of one form shares. */
export interface FormContextValue {
  form: LeafForm;
  /** The user may not change any value on this site. */
  readOnly: boolean;
  /** The user may change the values of shared fields. */
  editShared: boolean;
  /** The name of the site group, for the help text of shared fields. */
  groupName: string;
  /** The leaf, for the collapse state of blocks; `null` on a new leaf. */
  leaf: string | null;
  /** Prefixes the DOM ids of the form's controls, when a second form shares the page. */
  idPrefix?: string;
  /** On a site that follows another: its markers and "Use {site} version". */
  follow?: FollowContext | null;
}

export const FormContext = createContext<FormContextValue | null>(null);

/** The form context of the field being rendered. */
export function useFormContext(): FormContextValue {
  const context = useContext(FormContext);
  if (context === null) throw new Error("A field renders only inside a form.");
  return context;
}

/** Sees every render of a field component, for tests: the field's name and the component. */
export const RenderProbeContext = createContext<((name: string, component: string) => void) | null>(
  null,
);

/** Reports a render of a field component to the probe of the tree, if any. */
export function useRenderProbe(name: string, component: string): void {
  const probe = useContext(RenderProbeContext);
  probe?.(name, component);
}

/** The types whose control is a group of controls: the shell names a `fieldset` instead of a control. */
const GROUP_TYPES: ReadonlySet<string> = new Set([
  "struct",
  "multi-select",
  "link",
  "embed",
  "blocks",
  "list",
  "relation",
  "asset",
  "rich-text",
]);

/** The DOM id of a field's control; `prefix` tells the controls of a second form apart. */
export function controlId(path: FieldPath, prefix = ""): string {
  return `${prefix}field-${formatFieldPath(path).replace(/[^A-Za-z0-9_-]/g, "-")}`;
}

/** The DOM id of a field's control in the form being rendered. */
export function useControlId(path: FieldPath): string {
  return controlId(path, useContext(FormContext)?.idPrefix ?? "");
}

/** The value of a field from TanStack Form, and how to change it. */
export function useFieldValue(props: FieldProps): {
  value: unknown;
  setValue: (value: unknown) => void;
} {
  const { form } = useFormContext();
  const name = props.name;
  const value = useSelector(form.api.store, (state) => valueAt(state.values, name));
  const setValue = useCallback(
    (next: unknown) => {
      form.setValue(name, next);
    },
    [form, name],
  );
  return { value, setValue };
}

/** The `aria-*` wiring and blur handling of a field's control. */
interface ControlWiring {
  /** The control stands in a cell of a table, whose column header holds the help text. */
  inCell: boolean;
  describedBy: string | undefined;
  invalid: boolean;
  required: boolean;
  onBlur: (event?: FocusEvent) => void;
}

const ControlContext = createContext<ControlWiring | null>(null);

/** Whether the field is a cell of a table (see {@link TableCell}). */
export function useInCell(): boolean {
  return useContext(ControlContext)?.inCell === true;
}

/** The props a component spreads on its control: id, `aria-*`, disabled and blur. */
export function useControlProps(props: FieldProps): {
  id: string;
  "aria-describedby": string | undefined;
  "aria-invalid": true | undefined;
  "aria-required": true | undefined;
  disabled: boolean;
  onBlur: (event?: FocusEvent) => void;
} {
  const wiring = useContext(ControlContext);
  return {
    id: props.id,
    "aria-describedby": wiring?.describedBy,
    "aria-invalid": wiring?.invalid === true ? true : undefined,
    "aria-required": wiring?.required === true ? true : undefined,
    disabled: props.disabled,
    onBlur: wiring?.onBlur ?? (() => {}),
  };
}

/** The messages of the visible problems at exactly `path`, joined into one comparable string. */
function messagesAt(form: LeafForm, path: FieldPath): string {
  const key = formatFieldPath(path);
  return form
    .getState()
    .problems.filter((problem: Problem) => formatFieldPath(problem.path) === key)
    .filter((problem) => isVisible(form.getState(), problem))
    .map((problem) => tMessage(problem.key, argsOf(problem, form.schema)))
    .join("\u0000");
}

/** The arguments of a form problem's message. */
export function argsOf(
  problem: Problem,
  schema: SchemaDescription | null = null,
): Record<string, string | number> {
  return messageArgs(problem.key, problem.args, schema);
}

function Counter({
  form,
  name,
  max,
  id,
}: {
  form: LeafForm;
  name: string;
  max: number;
  id: string;
}) {
  const length = useSelector(form.api.store, (state) => {
    const value = valueAt(state.values, name);
    return typeof value === "string" ? codePoints(value) : 0;
  });
  return (
    <p id={id} className="text-sm text-muted">
      {t("field.counter", { length, max })}
    </p>
  );
}

/** The place of a field in a table of items. */
export interface TableCell {
  /** The number of the row, from 1: part of the control's name. */
  row: number;
  /** The DOM id of the column's help text, if it has one. */
  helpId: string | null;
}

interface FieldShellProps {
  field: FieldDescription;
  name: string;
  path: FieldPath;
  /** Set for a field in a table: the column header shows its label and help text. */
  cell?: TableCell;
}

/** One field: its shell and the registered component of its type. */
export const Field = memo(
  FieldShell,
  (a, b) =>
    a.field === b.field &&
    a.name === b.name &&
    a.cell?.row === b.cell?.row &&
    a.cell?.helpId === b.cell?.helpId &&
    formatFieldPath(a.path) === formatFieldPath(b.path),
);

/**
 * The follow marker of a field: "Not translated" or "Differs from {site}", while the value at its
 * path is the loaded one. Re-evaluated on every change of the values and of the form's state.
 */
function useFollowMark(form: LeafForm, follow: FollowContext | null, path: FieldPath) {
  const pathKey = formatFieldPath(path);
  const fromValues = useSelector(form.api.store, (state) =>
    followMark(follow?.state ?? null, parseFieldPath(pathKey), state.values, form.base),
  );
  // A save moves the base without touching the values.
  useFormState(form, (state) => state.baseVersion);
  return fromValues;
}

/** "Use {site} version": the followed site's current value at `path` goes into the form. */
function UseSource({
  follow,
  form,
  name,
  path,
}: {
  follow: FollowContext;
  form: LeafForm;
  name: string;
  path: FieldPath;
}) {
  return (
    <Button
      variant="ghost"
      onClick={() => {
        void follow
          .source(path)
          .then((found) => {
            if (found.found) form.setValue(name, found.value);
            else follow.failed();
          })
          .catch(() => {
            follow.failed();
          });
      }}
    >
      {t("field.useSource", { site: follow.siteName })}
    </Button>
  );
}

function FieldShell({ field, name, path, cell }: FieldShellProps) {
  const context = useFormContext();
  const { form } = context;
  const follow = context.follow ?? null;
  const mark = useFollowMark(form, follow, path);
  const language = useLanguage();
  const id = controlId(path, context.idPrefix ?? "");
  const disabledReason: FieldProps["disabledReason"] = context.readOnly
    ? "site"
    : field.shared && !context.editShared
      ? "shared"
      : null;
  const messages = useFormState(form, () => messagesAt(form, path));
  const errors = messages === "" ? [] : messages.split("\u0000");
  const pathKey = formatFieldPath(path);
  const onBlur = useCallback(() => {
    form.blur(parseFieldPath(pathKey));
  }, [form, pathKey]);

  const label = pickLabel(field.label, language);
  const help = field.help === null ? null : pickLabel(field.help, language);
  // A cell shows no counter; a text that is too long still shows its problem.
  const max =
    cell === undefined && field.type === "text" && typeof field.options["max"] === "number"
      ? field.options["max"]
      : null;
  const group = GROUP_TYPES.has(field.type);
  // `aria-required` fits an input, not a group of buttons, checkboxes or fields; such a group says
  // it in its description. The rich text editor is a textbox and carries `aria-required` itself.
  const requiredText = field.required && group && field.type !== "rich-text";
  const registered = (
    fieldRegistry as Readonly<
      Record<string, (typeof fieldRegistry)[keyof typeof fieldRegistry] | undefined>
    >
  )[field.type];
  const Component = registered ?? UnsupportedField;
  const sharedHelp = field.shared
    ? `${t("field.sharedHelp", { group: context.groupName })}${disabledReason === "shared" ? ` ${t("field.sharedLocked")}` : ""}`
    : null;
  const markText =
    mark === "untranslated"
      ? t("field.untranslated")
      : mark === "differs" && follow !== null
        ? t("field.differs", { site: follow.siteName })
        : null;
  const describedBy =
    [
      requiredText ? `${id}-required` : null,
      markText === null ? null : `${id}-follow`,
      sharedHelp === null ? null : `${id}-shared`,
      cell === undefined ? (help === null ? null : `${id}-help`) : cell.helpId,
      max === null ? null : `${id}-count`,
      errors.length === 0 ? null : `${id}-error`,
    ]
      .filter((part): part is string => part !== null)
      .join(" ") || undefined;
  const wiring = useMemo<ControlWiring>(
    () => ({
      inCell: cell !== undefined,
      describedBy,
      invalid: errors.length > 0,
      required: field.required,
      onBlur,
    }),
    [cell, describedBy, errors.length, field.required, onBlur],
  );
  const control = (
    <Component
      field={field}
      name={name}
      path={path}
      id={id}
      disabled={disabledReason !== null}
      disabledReason={disabledReason}
    />
  );

  const marker = field.required ? (
    <span aria-hidden="true" className="ml-0.5 text-danger">
      *
    </span>
  ) : null;
  const badge = field.shared ? <Badge>{t("field.shared")}</Badge> : null;
  const followMarker =
    markText === null ? null : (
      <span className="inline-flex flex-wrap items-center gap-2">
        <span
          id={`${id}-follow`}
          className="inline-flex items-center rounded-sm bg-surface-sunken px-1.5 text-xs font-medium text-muted"
        >
          {markText}
        </span>
        {mark === "differs" && follow !== null && disabledReason === null ? (
          <UseSource follow={follow} form={form} name={name} path={path} />
        ) : null}
      </span>
    );
  const texts: ReactNode = (
    <>
      {sharedHelp === null ? null : (
        <p id={`${id}-shared`} className="text-sm text-muted">
          {sharedHelp}
        </p>
      )}
      {help === null ? null : (
        <p id={`${id}-help`} className="text-sm text-muted">
          {help}
        </p>
      )}
    </>
  );
  const counter =
    max === null ? null : <Counter form={form} name={name} max={max} id={`${id}-count`} />;
  const problems: ReactNode = (
    <>
      {errors.length === 0 ? null : (
        <div id={`${id}-error`} className="flex flex-col gap-0.5">
          {errors.map((message) => (
            <p key={message} className="flex items-center gap-1 text-sm text-danger">
              <Icon icon={AlertCircle} name="alert-circle" />
              {message}
            </p>
          ))}
        </div>
      )}
    </>
  );

  if (cell !== undefined) {
    return (
      <ControlContext.Provider value={wiring}>
        <div
          data-field={pathKey}
          className="flex min-w-0 flex-col gap-1 [&_[role=switch]]:my-1 [&_svg]:shrink-0"
        >
          <VisuallyHidden>
            <label id={`${id}-label`} htmlFor={id}>
              {t("table.cell", { label, n: cell.row })}
            </label>
          </VisuallyHidden>
          {control}
          {followMarker}
          {problems}
        </div>
      </ControlContext.Provider>
    );
  }

  return (
    <ControlContext.Provider value={wiring}>
      {group ? (
        <fieldset
          data-field={pathKey}
          aria-describedby={describedBy}
          className={clsx("flex min-w-0 flex-col gap-2")}
        >
          <legend id={`${id}-label`} className="mb-1 text-base font-medium text-text">
            {label}
            {marker}
          </legend>
          {requiredText ? (
            <VisuallyHidden id={`${id}-required`}>{t("field.required")}</VisuallyHidden>
          ) : null}
          {badge === null && followMarker === null ? null : (
            <div className="flex flex-wrap items-center gap-2">
              {badge}
              {followMarker}
            </div>
          )}
          {texts}
          {control}
          {counter}
          {problems}
        </fieldset>
      ) : (
        <div data-field={pathKey} className="flex min-w-0 flex-col gap-1.5">
          <div className="flex items-center gap-2">
            <label id={`${id}-label`} htmlFor={id} className="text-base font-medium text-text">
              {label}
              {marker}
            </label>
            {badge}
            {followMarker}
            {/* The counter sits at the end of the label's row (admin-visual.md 5, Label). */}
            {counter === null ? null : <span className="ml-auto shrink-0">{counter}</span>}
          </div>
          {texts}
          {control}
          {problems}
        </div>
      )}
    </ControlContext.Provider>
  );
}

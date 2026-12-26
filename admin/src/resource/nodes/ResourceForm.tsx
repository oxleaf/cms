// A resource form: its fields through `<Field>` and the field registry, its widgets' editors, the
// client validation of the field types, the server's problems below their fields or at their
// widgets (the others in a summary), no double submit, and the conflict dialog of an update form
// with a version.

import { useEffect, useMemo, useRef, useState, type ReactNode, type SubmitEvent } from "react";
import { useAdminRouter } from "../../app/adminRouter";
import { useCurrentSite } from "../../app/currentSite";
import { useData } from "../../data/context";
import { AdminError, fieldProblems, staleInfo } from "../../data/errors";
import { useSchema } from "../../data/schema";
import { useSession } from "../../data/session";
import { controlId, Field, FormContext, type FormContextValue } from "../../form/Field";
import { useFormState, type LeafForm } from "../../form/model";
import { useUnsavedGuard } from "../../form/guard";
import { useFieldValues, useResourceForm } from "../../form/resource";
import { t, tMessage } from "../../i18n";
import { formatTime } from "../../i18n/format";
import { AlertDialog } from "../../ui/AlertDialog";
import { Button } from "../../ui/Button";
import { InlineError } from "../../ui/InlineError";
import { useDescription, useTimeZone } from "../context";
import { describeFields, initialValues, inputOf } from "../fields";
import { memberAt, type RefScope } from "../refs";
import { actorText, textOf } from "../texts";
import type { FormJson, ResourceJson } from "../types";
import { widgets } from "../widgets";
import { hasScope } from "../widgets/ScopeMatrix";
import { assignmentsProblem, rolesOf } from "../widgets/RoleAssignments";

/** What a form needs to reload its record after a conflict. */
export interface RecordSource {
  read: string;
  keyInput: string;
  id: string;
}

export interface ResourceFormProps {
  form: FormJson;
  resource: ResourceJson;
  scope: RefScope;
  /** Members the form sends besides its fields: the control's input, the record key, a slot's leaf. */
  input: Readonly<Record<string, unknown>>;
  /** The record an update form starts from. */
  record?: unknown;
  /** Where the record comes from, for "Reload" in the conflict dialog. */
  source?: RecordSource | null;
  /** Prefixes the ids of the controls, when two forms share the page. */
  idPrefix: string;
  /** The action succeeded: its output and the input it was sent. */
  onDone: (output: unknown, sent: Readonly<Record<string, unknown>>) => void | Promise<void>;
  /** The action failed with an error the form does not show itself. */
  onError: (error: AdminError) => void;
  /** The form, once made (a dialog asks it whether it is dirty). */
  onForm?: (form: LeafForm) => void;
  /** Buttons after the submit button ("Cancel" of a dialog). */
  actions?: ReactNode;
  /** Field inputs the form does not render; their values come from `input`. */
  hidden?: readonly string[];
  /** A page or inline form asks "Leave without saving?" while it is dirty; the guard's title. */
  guardTitle?: string;
}

/** The input a problem's path starts with: `assignments` of `assignments.0.panels`. */
function inputOfPath(path: string): string {
  return path.split(/[.[]/)[0] ?? "";
}

/** Whether two records give a form the same start: the same version and the same values. */
function sameRecord(
  fields: FormJson["fields"],
  version: FormJson["version"],
  a: unknown,
  b: unknown,
): boolean {
  if (a === b) return true;
  if (version !== null && memberAt(a, version) !== memberAt(b, version)) return false;
  return JSON.stringify(initialValues(fields, a)) === JSON.stringify(initialValues(fields, b));
}

/** A resource form. */
export function ResourceForm(props: ResourceFormProps) {
  const { form: description, resource, scope, idPrefix } = props;
  const data = useData();
  const router = useAdminRouter();
  const schema = useSchema();
  const session = useSession();
  const zone = useTimeZone();
  const describedResources = useDescription();
  // Relation and asset pickers search a site: the screen's, else the user's current one.
  const place = useCurrentSite();
  const hidden = props.hidden ?? [];
  const fields = description.fields.filter((field) => !hidden.includes(field.input));
  const textScope = { ...scope, resource, schema };
  const loadedOptions = memberAt(scope.data, "options");
  // The field descriptions are fixed for the form's life.
  const [described] = useState(() =>
    describeFields(fields, {
      scope: textScope,
      session,
      schema,
      loaded: null,
      loadedOptions,
      auditCodes: describedResources.labels.audit_codes,
    }),
  );
  const form = useResourceForm({
    schema,
    fields: described.fields,
    groups: described.groups,
    values: initialValues(fields, props.record ?? null),
    site: scope.site ?? place?.site.handle ?? "",
    data,
  });
  const onForm = props.onForm;
  useEffect(() => {
    onForm?.(form);
  }, [form, onForm]);
  const [submitted, setSubmitted] = useState(false);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const [conflict, setConflict] = useState<{ actor: string; time: string } | null>(null);
  const [summary, setSummary] = useState<string[]>([]);
  /**
   * The server's problems on a widget's input (`assignments`, `assignments.0.panels`): the message,
   * shown at the widget while its value is still the one that was refused.
   */
  const [widgetRefusals, setWidgetRefusals] = useState<
    readonly { input: string; value: unknown; text: string }[]
  >([]);
  const cancelRef = useRef<HTMLButtonElement>(null);
  /** The record the form's edits are based on: a save sends its version. */
  const basis = useRef<unknown>(props.record);
  const latest = useRef<unknown>(props.record);
  /** Whether the next newer record is the one this form saved. */
  const saved = useRef(false);
  // The screen can read the record again under the form. A form without edits takes it in. One with
  // edits stays based on its own record, so the server can tell that someone else was first.
  const takeRecord = () => {
    const record = latest.current;
    if (sameRecord(fields, description.version, record, basis.current)) return;
    const edited = form.getState().dirty;
    if (edited && !saved.current) return;
    saved.current = false;
    basis.current = record;
    if (!edited) form.loadDocument({ slug: "", fields: initialValues(fields, record) }, 0);
  };
  const take = useRef(takeRecord);
  useEffect(() => {
    take.current = takeRecord;
  });
  useEffect(() => {
    latest.current = props.record;
    take.current();
  }, [props.record]);
  const values = useFieldValues(form);
  const dirty = useFormState(form, (state) => state.dirty);
  const guard = useUnsavedGuard(props.guardTitle !== undefined && dirty, props.guardTitle ?? "");
  const roles = rolesOf(memberAt(scope.data, "options.roles"));

  const widgetProblem = (input: string): string | null => {
    const field = fields.find((candidate) => candidate.input === input);
    if (field === undefined) return null;
    if (field.widget === "scope_matrix") {
      return field.required && !hasScope(values[input]) ? t("tokens.scopeRequired") : null;
    }
    if (field.widget === "role_assignments")
      return assignmentsProblem(values[input], field.required);
    return null;
  };

  /** The client's problem of a widget, else the server's while its value is unchanged. */
  const widgetError = (input: string): string | null =>
    widgetProblem(input) ??
    widgetRefusals.find(
      (refusal) =>
        refusal.input === input && JSON.stringify(refusal.value) === JSON.stringify(values[input]),
    )?.text ??
    null;

  const widgetInputs = new Set(
    fields.filter((field) => field.type === "widget").map((field) => field.input),
  );

  /** The first field with a problem, else the first widget with one (`refused`: the server's). */
  const focusFirstProblem = (refused: ReadonlySet<string> = new Set()) => {
    for (const problem of form.problems) {
      const head = problem.path[0];
      if (head !== undefined && "field" in head && widgetInputs.has(head.field)) continue;
      const control = document.getElementById(controlId(problem.path, idPrefix));
      if (control !== null) {
        control.focus();
        return;
      }
    }
    const widget = fields.find(
      (field) =>
        field.type === "widget" &&
        (widgetProblem(field.input) !== null || refused.has(field.input)),
    );
    if (widget !== undefined) {
      document
        .getElementById(`${idPrefix}widget-${widget.input}`)
        ?.querySelector<HTMLElement>("input, select, button, [role='checkbox']")
        ?.focus();
    }
  };

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (busyRef.current) return;
    setSubmitted(true);
    const fieldsOk = form.check();
    const widgetsOk = fields.every(
      (field) => field.type !== "widget" || widgetProblem(field.input) === null,
    );
    if (!fieldsOk || !widgetsOk) {
      requestAnimationFrame(() => {
        focusFirstProblem();
      });
      return;
    }
    const sent: Record<string, unknown> = {
      ...props.input,
      ...inputOf(fields, form.values.fields),
    };
    if (description.version !== null) {
      sent["base_version"] = memberAt(basis.current, description.version);
    }
    busyRef.current = true;
    setBusy(true);
    setSummary([]);
    setWidgetRefusals([]);
    try {
      const output = await data.dispatchByName(description.action, sent);
      const changed = form.getState().dirty;
      form.loadDocument({ slug: "", fields: form.values.fields }, 0);
      // The saved record comes with the screen's reload, or came before this answer did.
      saved.current = changed;
      takeRecord();
      // Saved: a navigation that follows must not ask about the edits.
      if (props.guardTitle !== undefined) router.setGuard(null);
      await props.onDone(output, sent);
    } catch (error) {
      const failure =
        error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
      if (failure.kind === "validation_failed") {
        form.refuse(failure);
        const inputs = new Set(fields.map((field) => field.input));
        const problems = fieldProblems(failure);
        setSummary(
          problems
            .filter((problem) => !inputs.has(inputOfPath(problem.path)))
            .map((problem) => tMessage(problem.key, problem.args)),
        );
        // A widget shows the server's problems on its input (or below it) itself.
        const refusals = problems
          .filter((problem) => widgetInputs.has(inputOfPath(problem.path)))
          .map((problem) => ({
            input: inputOfPath(problem.path),
            value: form.values.fields[inputOfPath(problem.path)],
            text: tMessage(problem.key, problem.args),
          }));
        setWidgetRefusals(refusals);
        const refused = new Set(refusals.map((refusal) => refusal.input));
        requestAnimationFrame(() => {
          focusFirstProblem(refused);
        });
      } else if (failure.kind === "stale_version" && description.version !== null) {
        const info = staleInfo(failure);
        setConflict({
          actor: actorText(info?.actor ?? null, describedResources).text,
          time: info?.at === null || info === null ? "" : formatTime(info.at, zone),
        });
      } else {
        props.onError(failure);
      }
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const reloadRecord = async () => {
    setConflict(null);
    const source = props.source;
    if (source === null || source === undefined) return;
    try {
      const record = await data.readByName(source.read, { [source.keyInput]: source.id });
      basis.current = record;
      latest.current = record;
      saved.current = false;
      form.loadDocument({ slug: "", fields: initialValues(fields, record) }, 0);
      // The rows behind the form: a leaf slot's own, else the screen's.
      void (scope.slot?.reload?.() ?? router.reload());
    } catch (error) {
      props.onError(
        error instanceof AdminError ? error : new AdminError("internal", 0, String(error)),
      );
    }
  };

  const contextValue = useMemo<FormContextValue>(
    () => ({ form, readOnly: false, editShared: true, groupName: "", leaf: null, idPrefix }),
    [form, idPrefix],
  );

  return (
    <FormContext.Provider value={contextValue}>
      <form
        noValidate
        className="flex flex-col gap-4"
        data-dirty={dirty ? "true" : "false"}
        onSubmit={(event) => {
          void submit(event);
        }}
      >
        {summary.length === 0 ? null : (
          <div role="alert">
            <p>{t("resource.formProblems")}</p>
            <ul>
              {summary.map((text, index) => (
                <li key={index}>{text}</li>
              ))}
            </ul>
          </div>
        )}
        {fields.map((field) => {
          if (field.type !== "widget") {
            const fieldDescription = described.fields.find((entry) => entry.handle === field.input);
            return fieldDescription === undefined ? null : (
              <Field
                key={field.input}
                field={fieldDescription}
                name={`fields.${field.input}`}
                path={[{ field: field.input }]}
              />
            );
          }
          const label = textOf(field.label, textScope);
          const problem = submitted ? widgetError(field.input) : null;
          const setValue = (value: unknown) => {
            form.setValue(`fields.${field.input}`, value);
          };
          return (
            <div key={field.input} id={`${idPrefix}widget-${field.input}`}>
              {field.widget === "scope_matrix" ? (
                <widgets.scope_matrix.Editor
                  label={label}
                  value={values[field.input]}
                  onChange={setValue}
                  error={problem}
                />
              ) : field.widget === "role_assignments" ? (
                <widgets.role_assignments.Editor
                  label={label}
                  value={values[field.input]}
                  onChange={setValue}
                  roles={roles}
                  error={problem}
                />
              ) : (
                <InlineError>{t("resource.unsupported")}</InlineError>
              )}
            </div>
          );
        })}
        <div className="flex gap-2">
          <Button type="submit" variant="primary" busy={busy}>
            {textOf(description.submit, textScope)}
          </Button>
          {props.actions}
        </div>
      </form>
      {guard}
      <AlertDialog
        open={conflict !== null}
        onOpenChange={(open) => {
          if (!open) setConflict(null);
        }}
        title={t("resource.conflict.title", { type: textOf(resource.singular, textScope) })}
        description={t("resource.conflict.text", {
          actor: conflict?.actor ?? "",
          time: conflict?.time ?? "",
        })}
        initialFocus={cancelRef}
      >
        <Button
          type="button"
          variant="primary"
          onClick={() => {
            void reloadRecord();
          }}
        >
          {t("resource.conflict.reload")}
        </Button>
        <Button
          ref={cancelRef}
          type="button"
          variant="secondary"
          onClick={() => {
            setConflict(null);
          }}
        >
          {t("common.cancel")}
        </Button>
      </AlertDialog>
    </FormContext.Provider>
  );
}

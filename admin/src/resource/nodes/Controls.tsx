// The controls of a description: dispatch (with its confirmation, form dialog and show-once
// result), create, link and panel. A control shows only for a user who holds one of its needs and
// while its condition holds; the server authorizes every action again.

import {
  useId,
  useImperativeHandle,
  useRef,
  useState,
  type ReactNode,
  type Ref as ReactRef,
} from "react";
import { MoreHorizontal, Plus } from "lucide-react";
import { useAdminRouter } from "../../app/adminRouter";
import { useData } from "../../data/context";
import { AdminError } from "../../data/errors";
import { useSchema } from "../../data/schema";
import { useSession, type SessionData } from "../../data/session";
import type { LeafForm } from "../../form/model";
import { t } from "../../i18n";
import { AlertDialog } from "../../ui/AlertDialog";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { Icon } from "../../ui/Icon";
import { Menu } from "../../ui/Menu";
import { useToasts } from "../../ui/Toast";
import { VisuallyHidden } from "../../ui/VisuallyHidden";
import { showActionError } from "../errors";
import { holds, memberAt, resolveInput, resolveRef, str, type RefScope } from "../refs";
import { holdsPermission, textOf } from "../texts";
import type { ControlJson, FormJson, ResourceJson, SuccessJson } from "../types";
import { widgets } from "../widgets";
import { ResourceForm, type RecordSource } from "./ResourceForm";

/** Whether a control shows, and the reason it is disabled. */
export function controlState(
  control: ControlJson,
  scope: RefScope,
  session: SessionData | null,
  resource: ResourceJson,
): { visible: boolean; reason: string | null } {
  const site = resource.scope === "site" ? (scope.site ?? null) : null;
  const allowed =
    control.needs.length === 0 ||
    control.needs.some((need) => holdsPermission(session, need, site));
  const visible = allowed && (control.visible_when === null || holds(control.visible_when, scope));
  const reason =
    control.disabled_when !== null && holds(control.disabled_when.when, scope)
      ? textOf(control.disabled_when.reason, { ...scope, resource })
      : null;
  return { visible, reason };
}

/** An admin path of a description, with its `{site}` and `{id}` filled in. */
export function adminPath(path: string, site: string | null | undefined, id?: string): string {
  let out = path.replace("{site}", encodeURIComponent(site ?? ""));
  if (id !== undefined) out = out.replace("{id}", encodeURIComponent(id));
  return `/admin${out}`;
}

/** What a control does after its action succeeded, besides the toast. */
export interface SuccessHandlers {
  /** `remove_row`: the row's control succeeded. */
  onRemoveRow?: () => void;
}

/** A show-once result: the value, and the output and input of the action that gave it. */
interface ShowOnce {
  value: string;
  output: unknown;
  input: Record<string, unknown>;
}

/** What a host's owner may ask of it. */
export interface ControlHandle {
  activate(): void;
}

/** The text of the success toast, then what follows it. */
async function succeed(
  success: SuccessJson,
  context: {
    resource: ResourceJson;
    scope: RefScope;
    output: unknown;
    input: Readonly<Record<string, unknown>>;
    toasts: ReturnType<typeof useToasts>;
    navigate: (to: string) => Promise<void>;
    reload: () => Promise<void>;
    handlers: SuccessHandlers;
    schema: ReturnType<typeof useSchema>;
  },
): Promise<void> {
  const { resource, scope } = context;
  if (success.toast !== null) {
    context.toasts.success(
      textOf(success.toast, {
        ...scope,
        input: context.input,
        output: context.output,
        resource,
        schema: context.schema,
      }),
    );
  }
  switch (success.then) {
    case "remove_row":
      if (context.handlers.onRemoveRow === undefined) await context.reload();
      else context.handlers.onRemoveRow();
      return;
    case "to_index":
      await context.navigate(adminPath(resource.paths.index, scope.site));
      return;
    case "to_detail": {
      const key = memberAt(context.output, resource.record_key);
      if (resource.paths.detail !== null && key !== null) {
        await context.navigate(adminPath(resource.paths.detail, scope.site, str(key)));
      } else {
        await context.reload();
      }
      return;
    }
    default:
      await context.reload();
  }
}

/** The form of a dialog, with "Discard changes?" when it closes dirty. */
function FormDialog({
  open,
  title,
  form,
  resource,
  scope,
  input,
  record,
  source,
  idPrefix,
  onClose,
  onDone,
  onError,
  result,
}: {
  open: boolean;
  title: string;
  form: FormJson;
  resource: ResourceJson;
  scope: RefScope;
  input: Readonly<Record<string, unknown>>;
  record?: unknown;
  source?: RecordSource | null;
  idPrefix: string;
  onClose: () => void;
  onDone: (output: unknown, sent: Readonly<Record<string, unknown>>) => void | Promise<void>;
  onError: (error: AdminError) => void;
  /** The show-once view that replaces the form after success. */
  result: ReactNode;
}) {
  const formRef = useRef<LeafForm | null>(null);
  const [asking, setAsking] = useState(false);
  const keepRef = useRef<HTMLButtonElement>(null);
  const lastFocus = useRef<HTMLElement | null>(null);
  // A form opened from a leaf slot sends the slot's value for the field whose input is the slot's
  // leaf or site input, which it does not render; a form without that field gets neither
  // (admin-resources.md 11.3), since an action input denies unknown members.
  const fixed = Object.fromEntries(
    Object.entries(scope.slot?.fixed ?? {}).filter(([key]) =>
      form.fields.some((field) => field.input === key),
    ),
  );
  const close = () => {
    if (result === null && formRef.current?.dirty === true) {
      lastFocus.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setAsking(true);
      return;
    }
    onClose();
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) close();
      }}
      title={title}
    >
      {result ?? (
        <ResourceForm
          form={form}
          resource={resource}
          scope={scope}
          input={{ ...input, ...fixed }}
          hidden={Object.keys(fixed)}
          record={record}
          source={source ?? null}
          idPrefix={idPrefix}
          onForm={(made) => {
            formRef.current = made;
          }}
          onDone={onDone}
          onError={onError}
          actions={
            <Button type="button" variant="secondary" onClick={close}>
              {t("common.cancel")}
            </Button>
          }
        />
      )}
      {/* Inside the dialog: it returns focus to its opener only when focus is in its own tree. */}
      <AlertDialog
        open={asking}
        onOpenChange={(next) => {
          if (!next) setAsking(false);
        }}
        title={t("discard.title")}
        initialFocus={keepRef}
        finalFocus={() => lastFocus.current}
      >
        <Button
          ref={keepRef}
          type="button"
          variant="secondary"
          onClick={() => {
            setAsking(false);
          }}
        >
          {t("discard.keep")}
        </Button>
        <Button
          type="button"
          variant="danger"
          onClick={() => {
            setAsking(false);
            onClose();
          }}
        >
          {t("discard.discard")}
        </Button>
      </AlertDialog>
    </Dialog>
  );
}

/** The show-once view of an output member: the text, the read-only field, copy and "Done". */
function ShowOnceView({
  result,
  value,
  scope,
  onDone,
}: {
  result: NonNullable<ControlJson["result"]>;
  value: string;
  scope: RefScope;
  onDone: () => void;
}) {
  const toasts = useToasts();
  const fieldId = useId();
  return (
    <div className="flex flex-col gap-3">
      {result.text === null ? null : <p>{textOf(result.text, scope)}</p>}
      <label htmlFor={fieldId} className="font-medium">
        {textOf(result.label, scope)}
      </label>
      <input
        id={fieldId}
        readOnly
        value={value}
        className="h-8 rounded-md border border-border-strong bg-surface-sunken px-2.5 font-mono"
      />
      <div className="flex gap-2">
        <Button
          type="button"
          variant="secondary"
          onClick={() => {
            void navigator.clipboard.writeText(value).then(() => {
              if (result.copied !== null) toasts.success(textOf(result.copied, scope));
            });
          }}
        >
          {textOf(result.copy, scope)}
        </Button>
        <Button type="button" variant="primary" onClick={onDone}>
          {textOf(result.done, scope)}
        </Button>
      </div>
    </div>
  );
}

export interface ControlHostProps {
  control: ControlJson;
  resource: ResourceJson;
  scope: RefScope;
  /** `button`: the control's own button; `hidden`: only its dialogs (a menu item activates it). */
  mode: "button" | "hidden";
  /** The row's title, for the accessible name "{label} {title}" of a row's control. */
  rowTitle?: string | null;
  handlers?: SuccessHandlers;
  /** The record of a detail, and where it comes from. */
  record?: unknown;
  source?: RecordSource | null;
  buttonRef?: (element: HTMLButtonElement | null) => void;
  handle?: ReactRef<ControlHandle>;
}

/** One control: its button (or menu item's target) and its dialogs. */
export function ControlHost(props: ControlHostProps) {
  const { control, resource, scope } = props;
  const data = useData();
  const router = useAdminRouter();
  const toasts = useToasts();
  const session = useSession();
  const schema = useSchema();
  const busy = useRef(false);
  const [confirming, setConfirming] = useState(false);
  const [formOpen, setFormOpen] = useState(false);
  const [once, setOnce] = useState<ShowOnce | null>(null);
  // The shown result, for the one dismissal that completes it.
  const onceRef = useRef<ShowOnce | null>(null);
  // Per instance: repeated controls with the same label (one per row) need their own ids.
  const reasonId = useId();
  const [panelOpen, setPanelOpen] = useState(false);
  const confirmRef = useRef<HTMLButtonElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const state = controlState(control, scope, session, resource);
  const label = textOf(control.label, { ...scope, resource, schema });
  const textScope = { ...scope, resource, schema };

  const after = (success: SuccessJson, output: unknown, input: Readonly<Record<string, unknown>>) =>
    succeed(success, {
      resource,
      scope,
      output,
      input,
      toasts,
      navigate: (to) => router.navigate(to),
      reload: () => scope.slot?.reload?.() ?? router.reload(),
      handlers: props.handlers ?? {},
      schema,
    });

  const fail = (error: unknown) => {
    const failure =
      error instanceof AdminError ? error : new AdminError("internal", 0, String(error));
    showActionError(failure, control.errors, toasts, textScope);
  };

  /** The action of the control, chosen by the row's value for a `by` control. */
  const action = (): string | null => {
    if (control.by === null) return control.action;
    const value = memberAt(scope.row, control.by.member);
    return value === null ? null : (control.by.actions[str(value)] ?? null);
  };

  /** The control's input; a `by` control sends, of its members named like a `by` value, only the chosen one's. */
  const input = (): Record<string, unknown> => {
    const out = resolveInput(control.input, scope);
    if (control.by === null) return out;
    const chosen = str(memberAt(scope.row, control.by.member));
    const others = Object.keys(control.by.actions).filter((value) => value !== chosen);
    return Object.fromEntries(Object.entries(out).filter(([key]) => !others.includes(key)));
  };

  const dispatch = async () => {
    const name = action();
    if (name === null || busy.current) return;
    busy.current = true;
    const sent = input();
    try {
      const output = await data.dispatchByName(name, sent);
      await after(control.success, output, sent);
    } catch (error) {
      fail(error);
    } finally {
      busy.current = false;
    }
  };

  const activate = () => {
    if (state.reason !== null) return;
    switch (control.kind) {
      case "dispatch":
        if (control.form !== null) setFormOpen(true);
        else if (control.confirm !== null) setConfirming(true);
        else void dispatch();
        return;
      case "create":
        if (resource.create === null) return;
        if (resource.create.layout === "page" && resource.paths.create !== null) {
          void router.navigate(adminPath(resource.paths.create, scope.site));
        } else {
          setFormOpen(true);
        }
        return;
      case "link": {
        const to = control.to;
        if (to === null) return;
        if ("resource" in to) {
          const target = resource.handle === to.resource ? resource : null;
          const query = new URLSearchParams();
          for (const [key, value] of Object.entries(resolveInput(to.query, scope))) {
            query.set(key, str(value));
          }
          const path = target?.paths.index ?? pathOfHandle(to.resource);
          const search = query.toString();
          void router.navigate(
            `${adminPath(path, scope.site)}${search === "" ? "" : `?${search}`}`,
          );
        } else {
          const leaf = resolveRef(to.leaf, scope);
          const site = resolveRef(to.site, scope);
          if (typeof leaf === "string" && typeof site === "string") {
            void router.navigate(`/admin/sites/${site}/leaves/${leaf}`);
          }
        }
        return;
      }
      case "panel":
        setPanelOpen(true);
        return;
      default:
        return;
    }
  };

  /**
   * Closes the form dialog. After a show-once result, every way out ("Done", Escape, a press
   * outside) drops the value and runs the success step once; before it, nothing runs.
   */
  const dismiss = () => {
    const shown = onceRef.current;
    onceRef.current = null;
    setOnce(null);
    setFormOpen(false);
    if (shown !== null) void after(control.success, shown.output, shown.input);
  };

  useImperativeHandle(props.handle, () => ({ activate }));

  if (!state.visible) return null;
  const known = ["dispatch", "create", "link", "panel"].includes(control.kind);
  const form = control.kind === "create" ? resource.create : control.form;
  const formTitle = form === null || form.title === null ? label : textOf(form.title, textScope);
  const accessibleName =
    props.rowTitle === undefined || props.rowTitle === null
      ? undefined
      : t("resource.control", { label, title: props.rowTitle });
  const danger = control.confirm?.danger === true;
  // A control that creates a record: the create control, or a dispatch with a create form.
  const creates =
    control.kind === "create" || (control.kind === "dispatch" && control.form?.mode === "create");
  return (
    <>
      {props.mode === "button" ? (
        known ? (
          <Button
            ref={props.buttonRef}
            type="button"
            // The create control of a screen's header is its primary action; a row's controls
            // are ghost buttons (admin-visual.md 6).
            variant={props.rowTitle !== undefined ? "ghost" : creates ? "primary" : "secondary"}
            data-row-control={props.rowTitle === undefined ? undefined : ""}
            aria-label={accessibleName}
            aria-disabled={state.reason === null ? undefined : "true"}
            aria-describedby={state.reason === null ? undefined : reasonId}
            onClick={activate}
          >
            {creates && props.rowTitle === undefined ? <Icon icon={Plus} name="plus" /> : null}
            {label}
          </Button>
        ) : (
          <span>{t("resource.unsupported")}</span>
        )
      ) : null}
      {state.reason === null ? null : <VisuallyHidden id={reasonId}>{state.reason}</VisuallyHidden>}
      {control.confirm === null ? null : (
        <AlertDialog
          open={confirming}
          onOpenChange={(next) => {
            if (!next) setConfirming(false);
          }}
          title={textOf(control.confirm.title, textScope)}
          {...(control.confirm.text === null
            ? {}
            : { description: textOf(control.confirm.text, textScope) })}
          initialFocus={danger ? cancelRef : confirmRef}
        >
          <Button
            ref={cancelRef}
            type="button"
            variant="secondary"
            onClick={() => {
              setConfirming(false);
            }}
          >
            {t("common.cancel")}
          </Button>
          <Button
            ref={confirmRef}
            type="button"
            variant={danger ? "danger" : "primary"}
            data-danger={danger ? "true" : undefined}
            onClick={() => {
              setConfirming(false);
              void dispatch();
            }}
          >
            {textOf(control.confirm.confirm, textScope)}
          </Button>
        </AlertDialog>
      )}
      {form === null || !formOpen ? null : (
        <FormDialog
          open={formOpen}
          title={formTitle}
          form={form}
          resource={resource}
          scope={scope}
          input={control.kind === "create" ? resolveInput(control.input, scope) : input()}
          record={form.mode === "update" ? (scope.row ?? scope.record) : undefined}
          source={props.source ?? null}
          idPrefix={`${reasonId}-`}
          onClose={dismiss}
          onDone={async (output, sent) => {
            const member = control.result?.member;
            const value = member === undefined ? null : memberAt(output, member);
            if (control.result !== null && value !== null) {
              const shown = { value: str(value), output, input: { ...sent } };
              onceRef.current = shown;
              setOnce(shown);
              return;
            }
            setFormOpen(false);
            await after(control.kind === "create" ? form.success : control.success, output, sent);
          }}
          onError={fail}
          result={
            once === null || control.result === null ? null : (
              <ShowOnceView
                result={control.result}
                value={once.value}
                scope={textScope}
                onDone={dismiss}
              />
            )
          }
        />
      )}
      {control.kind === "panel" && control.widget === "audit_entry" && panelOpen ? (
        <widgets.audit_entry.Panel
          seq={memberAt(scope.row, resource.record_key)}
          open={panelOpen}
          onOpenChange={setPanelOpen}
        />
      ) : null}
    </>
  );
}

/** The index path of a resource known only by its handle: a core one's or an extension's. */
function pathOfHandle(handle: string): string {
  const dot = handle.indexOf(".");
  return dot === -1 ? `/${handle}` : `/${handle.slice(0, dot)}/${handle.slice(dot + 1)}`;
}

/** The controls of one row: one button, or a menu "Actions for {title}" for several. */
export function RowControls({
  controls,
  resource,
  scope,
  rowTitle,
  handlers,
  menuId,
  source = null,
}: {
  controls: readonly ControlJson[];
  resource: ResourceJson;
  scope: RefScope;
  rowTitle: string;
  handlers?: SuccessHandlers;
  /** The DOM id of the menu button of a row with several controls. */
  menuId: string;
  /** Where an update form reads the row's record again after a conflict. */
  source?: RecordSource | null;
}) {
  const session = useSession();
  const schema = useSchema();
  const handles = useRef<(ControlHandle | null)[]>([]);
  const visible = controls.filter(
    (control) => controlState(control, scope, session, resource).visible,
  );
  if (visible.length === 0) return null;
  if (visible.length === 1) {
    const [control] = visible;
    return control === undefined ? null : (
      <ControlHost
        control={control}
        resource={resource}
        scope={scope}
        mode="button"
        rowTitle={rowTitle}
        source={source}
        {...(handlers === undefined ? {} : { handlers })}
      />
    );
  }
  return (
    <>
      <Menu
        label={t("tree.actionsFor", { title: rowTitle })}
        triggerId={menuId}
        trigger={<Icon icon={MoreHorizontal} name="more" />}
        items={visible.map((control, index) => {
          const state = controlState(control, scope, session, resource);
          return {
            label: textOf(control.label, { ...scope, resource, schema }),
            disabled: state.reason !== null,
            ...(state.reason === null ? {} : { description: state.reason }),
            onSelect: () => {
              handles.current[index]?.activate();
            },
          };
        })}
      />
      {visible.map((control, index) => (
        <ControlHost
          key={index}
          control={control}
          resource={resource}
          scope={scope}
          mode="hidden"
          source={source}
          {...(handlers === undefined ? {} : { handlers })}
          handle={(handle: ControlHandle | null) => {
            handles.current[index] = handle;
          }}
        />
      ))}
    </>
  );
}

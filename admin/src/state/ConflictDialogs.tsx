import { useRef, useSyncExternalStore } from "react";
import { contentTypeOf, type SchemaDescription } from "../data/schema";
import type { LeafForm } from "../form/model";
import { pickLabel, t, type Language } from "../i18n";
import { formatTime } from "../i18n/format";
import { AlertDialog } from "../ui/AlertDialog";
import { Banner } from "../ui/Banner";
import { Button } from "../ui/Button";
import { InlineError } from "../ui/InlineError";
import {
  actorName as nameOf,
  changesFile,
  SLUG_KEY,
  type Conflict,
  type LeafConflict,
  type Newer,
  type Theirs,
} from "./conflict";
import type { Presence } from "./presence";

function timeOf(newer: Newer): string {
  return newer.at === null ? "" : formatTime(newer.at);
}

/** Offers a text file for saving, without a request: an object URL behind a download link. */
export function offerDownload(name: string, json: string): void {
  const url = URL.createObjectURL(new Blob([json], { type: "application/json" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 0);
}

function useConflictState<T extends Theirs>(conflict: Conflict<T>) {
  return useSyncExternalStore(conflict.subscribe, conflict.getState);
}

/** "{actor} saved a newer version at {time}." with "Review now", while the form is dirty. */
export function ConflictBanner<T extends Theirs>({ conflict }: { conflict: Conflict<T> }) {
  const { banner } = useConflictState(conflict);
  if (banner === null) return null;
  return (
    <Banner tone="warning">
      <span className="flex-1">
        {t("conflict.text", { actor: nameOf(banner.actor), time: timeOf(banner) })}
      </span>
      <Button
        onClick={() => {
          void conflict.openDialog();
        }}
      >
        {t("conflict.reviewNow")}
      </Button>
    </Banner>
  );
}

/** One list of the conflict dialog: its heading and the labels of the fields under it. */
export function FieldList({
  id,
  title,
  keys,
  label,
}: {
  id: string;
  title: string;
  keys: readonly string[];
  label: (key: string) => string;
}) {
  return (
    <div className="flex flex-col gap-1">
      <h3 id={id} className="text-sm font-semibold text-text">
        {title}
      </h3>
      <ul aria-labelledby={id} className="list-inside list-disc text-base text-text">
        {keys.map((key) => (
          <li key={key}>{label(key)}</li>
        ))}
      </ul>
      {keys.length === 0 ? (
        <p aria-hidden="true" className="text-sm text-muted">
          {t("conflict.none")}
        </p>
      ) : null}
    </div>
  );
}

/**
 * The conflict dialog ("This item changed while you were editing") and the trashed dialog ("This
 * item was moved to the trash") of a form, over its conflict flow (7.3).
 */
export function ConflictDialogs<T extends Theirs>({
  conflict,
  label,
  changes,
  exit,
  onExit,
}: {
  conflict: Conflict<T>;
  /** The label of a key of the dialog's lists. */
  label: (key: string) => string;
  /** The file "Download my changes" offers, built from the form. */
  changes: () => { name: string; json: string };
  /** The label of the trashed dialog's way out: "Go to {name}", or "Close" (7.3). */
  exit: string;
  onExit: () => void;
}) {
  const state = useConflictState(conflict);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const downloadRef = useRef<HTMLButtonElement>(null);
  const dialog = state.dialog;
  const newer = dialog?.newer ?? { actor: null, at: null };
  const actor = nameOf(newer.actor);
  const trashed = state.trashed;
  const trashActor = trashed === null ? "" : nameOf(trashed.actor);
  return (
    <>
      <AlertDialog
        open={dialog !== null}
        onOpenChange={(open) => {
          if (!open) conflict.cancel();
        }}
        title={t("conflict.title")}
        description={t("conflict.text", { actor, time: timeOf(newer) })}
        initialFocus={cancelRef}
        body={
          dialog?.phase === "ready" ? (
            <div className="flex flex-col gap-3">
              <FieldList
                id="conflict-both"
                title={t("conflict.both")}
                keys={dialog.view.both}
                label={label}
              />
              <FieldList
                id="conflict-theirs"
                title={t("conflict.onlyTheirs", { actor })}
                keys={dialog.view.onlyTheirs}
                label={label}
              />
            </div>
          ) : dialog?.phase === "failed" ? (
            <div className="flex flex-col items-start gap-2">
              <InlineError>{t("conflict.loadFailed")}</InlineError>
              <Button
                onClick={() => {
                  void conflict.openDialog(newer);
                }}
              >
                {t("common.tryAgain")}
              </Button>
            </div>
          ) : (
            <p aria-busy="true" className="text-sm text-muted" />
          )
        }
      >
        <Button
          variant="primary"
          disabled={dialog?.phase !== "ready"}
          onClick={() => {
            conflict.merge();
          }}
        >
          {t("conflict.merge")}
        </Button>
        <Button
          disabled={dialog?.phase !== "ready"}
          onClick={() => {
            void conflict.overwrite();
          }}
        >
          {t("conflict.overwrite")}
        </Button>
        <Button
          variant="danger"
          disabled={dialog?.phase !== "ready"}
          onClick={() => {
            conflict.discard();
          }}
        >
          {t("conflict.discard")}
        </Button>
        <Button
          ref={cancelRef}
          variant="ghost"
          onClick={() => {
            conflict.cancel();
          }}
        >
          {t("common.cancel")}
        </Button>
      </AlertDialog>
      <AlertDialog
        open={trashed !== null}
        onOpenChange={() => {
          // The item is gone: the dialog stays until the user leaves.
        }}
        title={t("conflict.trashed.title")}
        description={
          trashed === null
            ? ""
            : trashActor === "" || trashed.at === null
              ? // The read only said the item is gone: nobody is named.
                t("conflict.trashed.textUnknown")
              : t("conflict.trashed.text", { actor: trashActor, time: timeOf(trashed) })
        }
        initialFocus={downloadRef}
      >
        <Button
          ref={downloadRef}
          onClick={() => {
            const file = changes();
            offerDownload(file.name, file.json);
          }}
        >
          {t("conflict.trashed.download")}
        </Button>
        <Button variant="primary" onClick={onExit}>
          {exit}
        </Button>
      </AlertDialog>
    </>
  );
}

/** The conflict and trashed dialogs of a leaf form: field labels of its content type. */
export function LeafConflictDialogs({
  conflict,
  form,
  schema,
  language,
  goTo,
  onGoTo,
}: {
  conflict: LeafConflict;
  form: LeafForm;
  schema: SchemaDescription;
  language: Language;
  /** The leaf's panel, or its site when it is in no panel: the name in "Go to {name}". */
  goTo: string;
  /** Leaves for that panel or site, without the unsaved-changes guard. */
  onGoTo: () => void;
}) {
  const fields = contentTypeOf(schema, form.contentType)?.fields ?? [];
  const label = (key: string) => {
    if (key === SLUG_KEY) return t("leaf.slug");
    const field = fields.find((candidate) => candidate.handle === key);
    return field === undefined ? key : pickLabel(field.label, language);
  };
  return (
    <ConflictDialogs
      conflict={conflict}
      label={label}
      changes={() =>
        changesFile({
          leaf: form.leaf ?? "",
          site: form.site,
          contentType: form.contentType,
          baseVersion: form.baseVersion,
          values: form.values,
          savedAt: new Date().toISOString(),
        })
      }
      exit={t("conflict.trashed.goTo", { panel: goTo })}
      onExit={onGoTo}
    />
  );
}

function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter((part) => part !== "")
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? "")
    .join("");
}

/** The group "Also here": the other users who have the leaf open, by their initials. */
export function AlsoHere({ presence }: { presence: Presence | null }) {
  const state = useSyncExternalStore(
    presence?.subscribe ?? (() => () => {}),
    presence?.getState ?? (() => EMPTY),
  );
  if (state.present.length === 0) return null;
  return (
    <div role="group" aria-label={t("presence.label")} className="flex items-center -space-x-1">
      {state.present.map((user) => (
        <span
          key={user.user}
          role="img"
          aria-label={user.name}
          title={user.name}
          className="inline-flex size-6.5 items-center justify-center rounded-full border-2 border-surface bg-accent-subtle text-xs max-xl:size-5.5 max-xl:border font-semibold text-text"
        >
          {initials(user.name)}
        </span>
      ))}
    </div>
  );
}

const EMPTY = { present: [] } as const;

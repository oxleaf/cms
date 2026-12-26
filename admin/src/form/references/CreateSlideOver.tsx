// "Create new {type}" in a relation picker: the create form of a content type in a slide-over
// stacked over the picker. "Create and select" creates the leaf and hands it to the picker;
// closing a changed form asks "Discard changes?" first.

import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useData } from "../../data/context";
import { siteOf, useSchema, type ContentTypeDescription } from "../../data/schema";
import { useVersionWatcher } from "../../data/version";
import { pickLabel, t, useLanguage } from "../../i18n";
import { isShortcut, ownKey } from "../../lib/shortcuts";
import { AlertDialog } from "../../ui/AlertDialog";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { DialogActions } from "../../ui/DialogActions";
import { useToasts } from "../../ui/Toast";
import { blankFields } from "../blank";
import { controlId } from "../Field";
import { LeafFormView } from "../LeafFormView";
import { createLeafForm, useFormState, useLeafForm, type LeafForm } from "../model";
import { SlugField } from "../SlugField";
import type { PickedLeaf } from "./RelationPicker";

const ID_PREFIX = "slide-over-";

/** The slide-over; its form is mounted while it is open. */
export function CreateSlideOver({
  open,
  type,
  site,
  parent,
  onCreated,
  onCancel,
}: {
  open: boolean;
  type: ContentTypeDescription;
  site: string;
  parent: string | null;
  onCreated: (row: PickedLeaf) => void;
  onCancel: () => void;
}) {
  const language = useLanguage();
  const [asking, setAsking] = useState(false);
  const formRef = useRef<LeafForm | null>(null);
  const submitRef = useRef<(() => void) | null>(null);
  const returnTo = useRef<HTMLElement | null>(null);

  const requestClose = () => {
    if (formRef.current?.getState().dirty === true) {
      returnTo.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setAsking(true);
    } else {
      onCancel();
    }
  };

  // The slide-over's own shortcuts: Mod+Enter and Mod+S are "Create and select" (UX 6.6; the
  // create form has no save that stays). Only for keys pressed in the slide-over itself: a picker,
  // the alt text slide-over or a link popover a field opened keeps its keys, and the screen beneath,
  // whose window handler leaves its own form alone under a modal, does not see them.
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!ownKey(event)) return;
    if (
      ((event.metaKey || event.ctrlKey) && event.key === "Enter") ||
      isShortcut(event.nativeEvent, "s")
    ) {
      event.preventDefault();
      event.stopPropagation();
      submitRef.current?.();
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) requestClose();
      }}
      title={t("leaf.create.title", { type: pickLabel(type.label, language) })}
      variant="sheet"
      initialFocus={() => document.getElementById(controlId([{ field: type.title }], ID_PREFIX))}
      onKeyDown={onKeyDown}
    >
      {open ? (
        <SlideOverForm
          type={type}
          site={site}
          parent={parent}
          formRef={formRef}
          submitRef={submitRef}
          onCreated={onCreated}
          onCancel={requestClose}
        />
      ) : null}
      <AlertDialog
        open={asking}
        onOpenChange={(next) => {
          if (!next) setAsking(false);
        }}
        title={t("discard.title")}
        finalFocus={() => returnTo.current}
      >
        <Button
          onClick={() => {
            setAsking(false);
          }}
        >
          {t("discard.keep")}
        </Button>
        <Button
          variant="danger"
          onClick={() => {
            setAsking(false);
            onCancel();
          }}
        >
          {t("discard.discard")}
        </Button>
      </AlertDialog>
    </Dialog>
  );
}

function SlideOverForm({
  type,
  site,
  parent,
  formRef,
  submitRef,
  onCreated,
  onCancel,
}: {
  type: ContentTypeDescription;
  site: string;
  parent: string | null;
  formRef: React.RefObject<LeafForm | null>;
  /** "Create and select", for the slide-over's shortcuts. */
  submitRef: React.RefObject<(() => void) | null>;
  onCreated: (row: PickedLeaf) => void;
  onCancel: () => void;
}) {
  const data = useData();
  const schema = useSchema();
  const toasts = useToasts();
  const language = useLanguage();
  const watcher = useVersionWatcher();
  const typeLabel = pickLabel(type.label, language);
  const created = useRef<string | null>(null);
  const [values] = useState(() => ({ slug: "", fields: blankFields(type) }));
  const form = useLeafForm(values, (api) =>
    createLeafForm({
      schema: schema ?? { site_groups: [], capabilities: [], schema: {} },
      contentType: type.handle,
      values,
      baseVersion: null,
      site,
      parent,
      data,
      toasts,
      followSlug: true,
      texts: {
        saveFailed: () => t("toast.saveFailed"),
        denied: () => t("error.actionDenied"),
        created: () => t("toast.created", { type: typeLabel }),
      },
      onCreated: (leaf) => {
        created.current = leaf;
      },
      schemaStale: () => watcher?.isStale() === true,
      api,
    }),
  );
  useEffect(() => {
    formRef.current = form;
  }, [form, formRef]);
  // Busy from the create until `onCreated` closes the slide-over: the leaf exists meanwhile.
  const busy = useFormState(
    form,
    (state) => state.save.phase === "saving" || state.created !== null,
  );
  const title = useFormState(form, () => form.values.fields[type.title]);
  const place = schema === null ? null : siteOf(schema, site);

  const createAndSelect = async () => {
    if (!(await form.saveNow())) return;
    const leaf = created.current;
    if (leaf === null) return;
    let row: PickedLeaf = {
      leaf,
      title: typeof title === "string" ? title : "",
      content_type: type.handle,
      path: null,
      status: "draft",
    };
    try {
      const answer = await data.read("ref_summaries", { site, leaves: [leaf], assets: [] });
      const summary = answer.leaves[leaf];
      if (summary !== null && summary !== undefined) {
        row = { ...row, ...summary, leaf };
      }
    } catch {
      // The row shows what the form knows.
    }
    onCreated(row);
  };

  useEffect(() => {
    submitRef.current = () => {
      void createAndSelect();
    };
  });

  return (
    <div className="flex flex-col gap-4">
      <LeafFormView
        form={form}
        title={typeof title === "string" && title !== "" ? title : t("common.untitled")}
        readOnly={false}
        editShared
        groupName={place?.group.name ?? ""}
        leaf={null}
        idPrefix={ID_PREFIX}
      />
      {type.routable ? (
        <SlugField form={form} parentPath={null} disabled={false} idPrefix={ID_PREFIX} />
      ) : null}
      <DialogActions>
        <Button onClick={onCancel}>{t("common.cancel")}</Button>
        <Button
          variant="primary"
          busy={busy}
          onClick={() => {
            void createAndSelect();
          }}
        >
          {t("relation.createAndSelect")}
        </Button>
      </DialogActions>
    </div>
  );
}

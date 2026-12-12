// "Add alt text" on an asset card: the asset's form in a slide-over over the leaf. Saving it
// dispatches UpdateAsset only; the leaf form is not touched.

import { useEffect, useRef, useState } from "react";
import { useData } from "../../data/context";
import { t } from "../../i18n";
import { isShortcut, ownKey } from "../../lib/shortcuts";
import { AlertDialog } from "../../ui/AlertDialog";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { useToasts } from "../../ui/Toast";
import { AssetMetaForm } from "./AssetForm";
import { createAssetForm, useAssetForm, type AssetDoc, type AssetForm } from "./model";

/** The slide-over; it reads the asset when it opens and closes after a save. */
export function AltSlideOver({
  asset,
  title,
  onClose,
  onSaved,
}: {
  /** The asset to edit; `null` while closed. */
  asset: string | null;
  /** Its file name, the slide-over's name. */
  title: string;
  onClose: () => void;
  onSaved: (asset: AssetDoc) => void;
}) {
  const data = useData();
  const [loaded, setLoaded] = useState<AssetDoc | null>(null);
  const doc = loaded !== null && loaded.id === asset ? loaded : null;
  const [asking, setAsking] = useState(false);
  const formRef = useRef<AssetForm | null>(null);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });

  useEffect(() => {
    if (asset === null) return undefined;
    let active = true;
    data
      .read("asset_get", { asset })
      .then((answer) => {
        if (active) setLoaded(answer);
      })
      .catch(() => {
        if (active) close.current();
      });
    return () => {
      active = false;
    };
  }, [asset, data]);

  const requestClose = () => {
    if (formRef.current?.getState().dirty === true) setAsking(true);
    else onClose();
  };

  return (
    <Dialog
      open={asset !== null}
      onOpenChange={(next) => {
        if (!next) requestClose();
      }}
      title={title}
      variant="sheet"
      onKeyDown={(event) => {
        // Mod+S saves the slide-over's form; a dialog it opened keeps the key from it.
        if (!isShortcut(event.nativeEvent, "s")) return;
        event.preventDefault();
        if (ownKey(event)) void formRef.current?.save();
      }}
    >
      {doc === null ? (
        <p aria-busy="true" className="text-base text-muted" />
      ) : (
        <SlideOverForm
          key={doc.id}
          asset={doc}
          formRef={formRef}
          onSaved={(saved) => {
            onSaved(saved);
            onClose();
          }}
          onTrashedClose={() => {
            // The asset is in the trash: "Close" ends the slide-over without asking, and the
            // user stays on the leaf with its form as it was (7.3 "Other forms").
            onClose();
          }}
        />
      )}
      <AlertDialog
        open={asking}
        onOpenChange={(next) => {
          if (!next) setAsking(false);
        }}
        title={t("discard.title")}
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
            onClose();
          }}
        >
          {t("discard.discard")}
        </Button>
      </AlertDialog>
    </Dialog>
  );
}

function SlideOverForm({
  asset,
  formRef,
  onSaved,
  onTrashedClose,
}: {
  asset: AssetDoc;
  formRef: React.RefObject<AssetForm | null>;
  onSaved: (asset: AssetDoc) => void;
  /** "Close" in the trashed dialog. */
  onTrashedClose: () => void;
}) {
  const data = useData();
  const toasts = useToasts();
  const form = useAssetForm(() =>
    createAssetForm({
      asset,
      data,
      toasts,
      onSaved: (saved) => {
        toasts.success(t("asset.saved"));
        onSaved(saved);
      },
      onNoChanges: () => {
        toasts.success(t("toast.noChanges"));
      },
      onFailed: (_error, retry) => {
        toasts.persistent(t("toast.saveFailed"), retry);
      },
    }),
  );
  useEffect(() => {
    formRef.current = form;
    return () => {
      formRef.current = null;
    };
  }, [form, formRef]);
  return (
    <AssetMetaForm
      form={form}
      idPrefix="alt-slide-over"
      exit={t("common.close")}
      onExit={onTrashedClose}
    />
  );
}

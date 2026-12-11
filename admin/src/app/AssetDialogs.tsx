import { useCallback, useEffect, useRef, useState, type SubmitEvent } from "react";
import { useData } from "../data/context";
import { AdminError, fieldProblems } from "../data/errors";
import { runBulk } from "../data/bulk";
import { useSchema } from "../data/schema";
import { messageArgs } from "../form/messages";
import { t, tMessage } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Combobox, type ComboboxOption } from "../ui/Combobox";
import { Dialog } from "../ui/Dialog";
import { TextInput } from "../ui/TextInput";
import { useToasts } from "../ui/Toast";
import { useAdminRouter } from "./adminRouter";
import type { FolderRow } from "./FolderTree";

/** An asset a bulk control acts on. */
export interface SelectedAsset {
  id: string;
  filename: string;
}

/** A folder segment: letters, digits, "-" and "_", 1 to 64 characters. */
const SEGMENT = /^[A-Za-z0-9_-]{1,64}$/;

/** The options of a folder combobox: "All assets" for the root, then every folder by path. */
export function folderOptions(folders: readonly FolderRow[]): ComboboxOption[] {
  return [
    { value: "", label: t("assets.allAssets") },
    ...folders.map((folder) => ({ value: folder.path, label: folder.path })),
  ];
}

/** How a folder is named in a message: its path, or "All assets" for the root. */
export function folderLabel(path: string): string {
  return path === "" ? t("assets.allAssets") : path;
}

/**
 * "New folder": the dialog with "Folder name", which creates the folder inside `parent` (""
 * for the root) and hands its path to `onCreated`.
 */
export function NewFolderDialog({
  open,
  parent,
  onClose,
  onCreated,
}: {
  open: boolean;
  parent: string;
  onClose: () => void;
  onCreated: (path: string) => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("assets.newFolder")}
      initialFocus={inputRef}
    >
      {open ? (
        <NewFolderForm
          parent={parent}
          inputRef={inputRef}
          onClose={onClose}
          onCreated={onCreated}
        />
      ) : null}
    </Dialog>
  );
}

function NewFolderForm({
  parent,
  inputRef,
  onClose,
  onCreated,
}: {
  parent: string;
  inputRef: React.RefObject<HTMLInputElement | null>;
  onClose: () => void;
  onCreated: (path: string) => void;
}) {
  const data = useData();
  const schema = useSchema();
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (busy) return;
    const segment = name.trim();
    if (!SEGMENT.test(segment)) {
      setError(tMessage("asset.folder.invalidName"));
      return;
    }
    const path = parent === "" ? segment : `${parent}/${segment}`;
    setBusy(true);
    try {
      const created = await data.dispatch("folder_create", { folder: path });
      onCreated(created.folder.path);
    } catch (failure) {
      const problem =
        failure instanceof AdminError && failure.kind === "validation_failed"
          ? fieldProblems(failure)[0]
          : undefined;
      setError(
        problem === undefined
          ? t("error.actionFailed")
          : tMessage(problem.key, messageArgs(problem.key, problem.args, schema)),
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        void submit(event);
      }}
    >
      <TextInput
        ref={inputRef}
        label={t("assets.folderName")}
        value={name}
        error={error}
        onChange={(event) => {
          setName(event.target.value);
          setError(null);
        }}
      />
      <div className="flex justify-end gap-2">
        <Button type="button" variant="ghost" onClick={onClose}>
          {t("common.cancel")}
        </Button>
        <Button type="submit" variant="primary" busy={busy}>
          {t("assets.create")}
        </Button>
      </div>
    </form>
  );
}

/** "Move to folder…": a combobox "Folder", then one `MoveAsset` per asset. */
export function MoveAssetsDialog({
  open,
  assets,
  folders,
  onClose,
  onMoved,
}: {
  open: boolean;
  assets: readonly SelectedAsset[];
  folders: readonly FolderRow[];
  onClose: () => void;
  onMoved: () => void;
}) {
  const data = useData();
  const toasts = useToasts();
  const [target, setTarget] = useState<ComboboxOption | null>(null);
  const [busy, setBusy] = useState(false);

  const move = async () => {
    if (busy || target === null) return;
    setBusy(true);
    const result = await runBulk(assets, (asset) =>
      data.dispatch("asset_move", { asset: asset.id, folder: target.value }),
    );
    setBusy(false);
    if (result.succeeded.length > 0) {
      toasts.success(
        t("assets.move.done", { n: result.succeeded.length, folder: folderLabel(target.value) }),
      );
    }
    if (result.failed.length > 0) toasts.error(t("error.actionFailed"));
    onMoved();
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("assets.move.title")}
    >
      <div className="flex flex-col gap-4">
        <Combobox
          label={t("assets.col.folder")}
          options={folderOptions(folders)}
          value={target}
          onValueChange={setTarget}
        />
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            disabled={target === null}
            onClick={() => {
              void move();
            }}
          >
            {t("assets.move.confirm")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

/**
 * "Delete" in the bulk bar: moves the selected assets to the trash. It keeps the selection it
 * opened with, whatever its parent renders meanwhile. Assets in use are listed with "Can't delete:
 * used in {n} places" and skipped; while the usages of an asset could not be read, it is unknown,
 * not unused, and "Move to trash" waits for "Try again".
 */
export function BulkTrashAssetsDialog({
  open,
  assets: selected,
  onClose,
  onDone,
}: {
  open: boolean;
  assets: readonly SelectedAsset[];
  onClose: () => void;
  onDone: () => void;
}) {
  const data = useData();
  const toasts = useToasts();
  const router = useAdminRouter();
  // The dialog is mounted when it opens: the selection of that moment.
  const [assets] = useState(selected);
  // The usages of each asset; `null` for an asset whose read failed.
  const [usedIn, setUsedIn] = useState<ReadonlyMap<string, number | null> | null>(null);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  /** `known` with the usages of every asset it does not hold yet, read one after the other. */
  const readUsages = useCallback(
    async (known: ReadonlyMap<string, number | null>) => {
      const counts = new Map(known);
      for (const asset of assets) {
        if (typeof counts.get(asset.id) === "number") continue;
        try {
          const usages = await data.read("asset_usages", { asset: asset.id });
          counts.set(asset.id, usages.total);
        } catch {
          counts.set(asset.id, null);
        }
      }
      return counts;
    },
    [assets, data],
  );

  useEffect(() => {
    if (!open) return undefined;
    // `as boolean`: the cleanup sets it, which the narrowing of TypeScript does not see.
    let active = true as boolean;
    void readUsages(new Map()).then((counts) => {
      if (active) setUsedIn(counts);
    });
    return () => {
      active = false;
    };
  }, [open, readUsages]);

  /** "Try again": reads the usages that failed. */
  const retry = async () => {
    const known = usedIn ?? new Map<string, number | null>();
    setUsedIn(null);
    setUsedIn(await readUsages(known));
  };

  const unknown = usedIn !== null && assets.some((asset) => usedIn.get(asset.id) === null);
  const deletable = assets.filter((asset) => usedIn?.get(asset.id) === 0);

  const remove = async () => {
    if (busy) return;
    setBusy(true);
    const result = await runBulk(deletable, (asset) =>
      data.dispatch("asset_delete", { asset: asset.id }),
    );
    setBusy(false);
    if (result.succeeded.length > 0) {
      toasts.success(t("list.bulkTrash.done", { k: result.succeeded.length }), {
        label: t("trash.view"),
        onClick: () => {
          void router.navigate("/admin/trash");
        },
      });
    }
    if (result.failed.length > 0) toasts.error(t("error.actionFailed"));
    onDone();
  };

  return (
    <AlertDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("list.bulkTrash.title", { n: assets.length })}
      description={t("assets.bulkTrash.text")}
      initialFocus={cancelRef}
      body={
        <div className="flex flex-col gap-3">
          <ul aria-busy={usedIn === null ? true : undefined} className="flex flex-col gap-2">
            {assets.map((asset) => {
              const count = usedIn?.get(asset.id);
              return (
                <li key={asset.id} className="flex flex-col">
                  <span className="text-base font-medium text-text">{asset.filename}</span>
                  {typeof count === "number" && count > 0 ? (
                    <span className="text-sm text-danger">
                      {t("list.bulkTrash.skipped", { n: count })}
                    </span>
                  ) : null}
                </li>
              );
            })}
          </ul>
          {unknown ? (
            <div role="alert" className="flex items-center justify-between gap-2">
              <span className="text-sm text-danger">{t("error.actionFailed")}</span>
              <Button
                variant="ghost"
                onClick={() => {
                  void retry();
                }}
              >
                {t("common.tryAgain")}
              </Button>
            </div>
          ) : null}
        </div>
      }
    >
      <Button ref={cancelRef} onClick={onClose}>
        {t("common.cancel")}
      </Button>
      <Button
        variant="danger"
        busy={busy}
        disabled={usedIn === null || unknown || deletable.length === 0}
        onClick={() => {
          void remove();
        }}
      >
        {t("common.moveToTrash")}
      </Button>
    </AlertDialog>
  );
}

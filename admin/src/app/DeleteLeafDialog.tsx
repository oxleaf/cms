import { useCallback, useEffect, useRef, useState } from "react";
import { useData } from "../data/context";
import { AdminError } from "../data/errors";
import { siteOf, useSchema, type SchemaDescription } from "../data/schema";
import type { AdminData } from "../data/client";
import { parseFieldPath } from "../form/paths";
import type { Fields } from "../form/types";
import { pathLabels } from "../form/validation/labels";
import { t, useLanguage, type Language } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Checkbox";
import { Link } from "../ui/Link";
import { useToasts } from "../ui/Toast";
import { runAction } from "./actions";
import { useAdminRouter } from "./adminRouter";

/** One leaf and site that references the subtree, with the field paths. */
export interface UsageRow {
  leaf: string;
  site: string;
  title: string;
  content_type: string;
  paths: readonly { field_path: string; in_draft?: boolean }[];
  /** The document the paths point into, when a path passes a block: its labels need the types. */
  fields?: Fields;
}

/** Whether a field path passes a block or list item (a `_uid` segment). */
function passesItem(path: string): boolean {
  return parseFieldPath(path).some((segment) => "uid" in segment);
}

/** At most this many `leaf_get` reads for usage labels run at once. */
const DOCUMENT_READS = 4;

/** A usage row with the document its labels need: `leaf_get` when a path passes a block. */
async function withDocument(data: AdminData, row: UsageRow): Promise<UsageRow> {
  if (!row.paths.some((path) => passesItem(path.field_path))) return row;
  const live = row.paths.every((path) => path.in_draft === false);
  try {
    const doc = await data.read("leaf_get", {
      leaf: row.leaf,
      site: row.site,
      ...(live ? { variant: "live" as const } : {}),
    });
    return { ...row, fields: (doc as { fields?: Fields }).fields ?? {} };
  } catch {
    return row;
  }
}

/** The usage rows with the documents their labels need, at most `DOCUMENT_READS` reads at once. */
export async function withDocuments(
  data: AdminData,
  rows: readonly UsageRow[],
): Promise<UsageRow[]> {
  const out = [...rows];
  let next = 0;
  const worker = async () => {
    while (next < rows.length) {
      const index = next;
      next += 1;
      const row = rows[index];
      if (row !== undefined) out[index] = await withDocument(data, row);
    }
  };
  await Promise.all(Array.from({ length: Math.min(DOCUMENT_READS, rows.length) }, worker));
  return out;
}

/** A usage's field path as labels joined by " › ": "Blocks › Call to action › Link". */
export function usageLabel(
  schema: SchemaDescription | null,
  row: UsageRow,
  path: string,
  language: Language,
): string {
  if (schema === null) return path;
  return pathLabels(
    parseFieldPath(path),
    schema,
    row.content_type,
    language,
    row.fields ?? {},
  ).join(" › ");
}

/**
 * Moving a leaf and its subtree to the trash: the confirmation, with the number of child items
 * and a required checkbox when there are any; or, when something outside the subtree uses it, the
 * places that use it and only "Close". While the check cannot be read, the dialog shows the load
 * error with "Try again" and "Move to trash" stays disabled.
 */
export function DeleteLeafDialog({
  open,
  onClose,
  leaf,
  title,
  groupName,
  onDeleted,
}: {
  open: boolean;
  onClose: () => void;
  leaf: string;
  title: string;
  groupName: string;
  onDeleted: (leaf: string) => void;
}) {
  const data = useData();
  const schema = useSchema();
  const language = useLanguage();
  const toasts = useToasts();
  const router = useAdminRouter();
  // `total` counts every blocking usage; `blocking` holds only those in leaves the user may view.
  // `failed`: the check could not be read, so the dialog knows neither (admin-architecture 11.1).
  const [check, setCheck] = useState<
    { childCount: number; blocking: readonly UsageRow[]; total: number } | "failed" | null
  >(null);
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  /** The delete check with the documents its usage labels need, or "failed". */
  const readCheck = useCallback(async () => {
    try {
      const result = await data.read("leaf_delete_check", { leaf });
      const blocking = await withDocuments(data, result.blocking);
      return { childCount: result.child_count, blocking, total: result.total };
    } catch {
      return "failed" as const;
    }
  }, [data, leaf]);

  // The dialog is mounted when it opens, so its state starts empty.
  useEffect(() => {
    if (!open) return undefined;
    let active = true;
    void readCheck().then((result) => {
      if (active) setCheck(result);
    });
    return () => {
      active = false;
    };
  }, [open, readCheck]);

  const remove = async () => {
    if (busy) return;
    setBusy(true);
    // `as boolean`: `perform` sets it, which the narrowing of TypeScript does not see.
    let inUse = false as boolean;
    const result = await runAction({
      data,
      toasts,
      perform: async () => {
        try {
          return await data.dispatch("leaf_delete", { leaf });
        } catch (error) {
          if (error instanceof AdminError && error.kind === "in_use") inUse = true;
          throw error;
        }
      },
    });
    setBusy(false);
    if (inUse) {
      // Something started to use the subtree since the dialog opened: show where.
      setCheck(await readCheck());
      return;
    }
    if (result === undefined) return;
    toasts.success(t("leaf.trash.done", { title }), {
      label: t("trash.view"),
      onClick: () => {
        void router.navigate("/admin/trash");
      },
    });
    onClose();
    onDeleted(leaf);
  };

  const loaded = check === null || check === "failed" ? null : check;
  const blocked = loaded !== null && loaded.total > 0;
  const childCount = loaded?.childCount ?? 0;
  const siteName = (handle: string): string =>
    (schema === null ? null : siteOf(schema, handle))?.site.name ?? handle;

  return (
    <AlertDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={blocked ? t("leaf.cantDelete", { title }) : t("leaf.trash.title", { title })}
      initialFocus={cancelRef}
      {...(blocked || loaded === null
        ? {}
        : { description: t("leaf.trash.text", { title, group: groupName }) })}
      body={
        check === null ? (
          <p aria-busy="true" className="text-base text-muted" />
        ) : check === "failed" ? (
          <div role="alert" className="flex items-center justify-between gap-2">
            <span className="text-sm text-danger">{t("error.actionFailed")}</span>
            <Button
              variant="ghost"
              onClick={() => {
                setCheck(null);
                void readCheck().then(setCheck);
              }}
            >
              {t("common.tryAgain")}
            </Button>
          </div>
        ) : blocked ? (
          <div className="flex flex-col gap-2">
            <p className="text-base font-medium text-text">{t("leaf.usedIn")}</p>
            <ul className="flex flex-col gap-1">
              {check.blocking.flatMap((row) =>
                row.paths.map((path) => (
                  <li key={`${row.leaf}-${row.site}-${path.field_path}`}>
                    <Link to={`/admin/sites/${row.site}/leaves/${row.leaf}`}>
                      {`${row.title === "" ? t("common.untitled") : row.title} · ${siteName(row.site)} · ${usageLabel(schema, row, path.field_path, language)}`}
                    </Link>
                  </li>
                )),
              )}
            </ul>
          </div>
        ) : childCount > 0 ? (
          <div className="flex flex-col gap-3">
            <p className="text-base text-text">{t("leaf.trash.children", { n: childCount })}</p>
            <Checkbox checked={confirmed} onCheckedChange={setConfirmed}>
              {t("leaf.trash.confirmChildren", { n: childCount })}
            </Checkbox>
          </div>
        ) : undefined
      }
    >
      {blocked ? (
        <Button ref={cancelRef} onClick={onClose}>
          {t("common.close")}
        </Button>
      ) : (
        <>
          <Button ref={cancelRef} onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="danger"
            busy={busy}
            disabled={loaded === null || (childCount > 0 && !confirmed)}
            onClick={() => {
              void remove();
            }}
          >
            {t("common.moveToTrash")}
          </Button>
        </>
      )}
    </AlertDialog>
  );
}

import { useCallback, useEffect, useRef, useState } from "react";
import { useData } from "../data/context";
import { AdminError } from "../data/errors";
import { siteOf, useSchema, type SchemaDescription } from "../data/schema";
import { schemaPathLabels } from "../form/validation/labels";
import { t, useLanguage, type Language } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Checkbox";
import { Link } from "../ui/Link";
import { useToasts } from "../ui/Toast";
import { afterReadFailure, readFailure, runAction, type ReadFailure } from "./actions";
import { useAdminRouter } from "./adminRouter";
import { ReadFailureAlert } from "./ReadFailureAlert";

/** One leaf and site that references the subtree, with the field paths. */
interface UsageRow {
  leaf: string;
  site: string;
  title: string;
  content_type: string;
  /** Each field path with its schema path, which names the block types along it. */
  paths: readonly { field_path: string; schema_path: string }[];
}

/**
 * A usage's field path as labels joined by " › " ("Blocks › Call to action › Link"), read from its
 * schema path, so no document of the referencing leaf is needed.
 */
export function usageLabel(
  schema: SchemaDescription | null,
  contentType: string,
  schemaPath: string,
  language: Language,
): string {
  if (schema === null) return schemaPath;
  return schemaPathLabels(schemaPath, schema, contentType, language).join(" › ");
}

/**
 * Moving a leaf and its subtree to the trash: the confirmation, with the number of child items
 * and a required checkbox when there are any; or, when something outside the subtree uses it, the
 * number of places that use it, the ones the user may view, and only "Close". While the check
 * cannot be read, the dialog shows why ("Try again" for a transient failure) and "Move to trash"
 * stays disabled.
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
  // `failure`: the check could not be read, so the dialog knows neither (admin-architecture 11.1).
  const [check, setCheck] = useState<
    | { childCount: number; blocking: readonly UsageRow[]; total: number }
    | { failure: ReadFailure }
    | null
  >(null);
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  /** The delete check, or why it could not be read. */
  const readCheck = useCallback(async () => {
    try {
      const result = await data.read("leaf_delete_check", { leaf });
      return { childCount: result.child_count, blocking: result.blocking, total: result.total };
    } catch (error) {
      afterReadFailure(data, error);
      return { failure: readFailure(error) };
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

  const loaded = check === null || "failure" in check ? null : check;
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
      {...(loaded === null
        ? {}
        : blocked
          ? { description: t("leaf.usedPlaces", { n: loaded.total }) }
          : { description: t("leaf.trash.text", { title, group: groupName }) })}
      body={
        check === null ? (
          <p aria-busy="true" className="text-base text-muted" />
        ) : "failure" in check ? (
          <ReadFailureAlert
            failure={check.failure}
            onRetry={() => {
              setCheck(null);
              void readCheck().then(setCheck);
            }}
          />
        ) : blocked ? (
          // The rows the user may view; `total` above also counts the others.
          check.blocking.length === 0 ? undefined : (
            <div className="flex flex-col gap-2">
              <p className="text-base font-medium text-text">{t("leaf.usedIn")}</p>
              <ul className="flex flex-col gap-1">
                {check.blocking.flatMap((row) =>
                  row.paths.map((path) => (
                    <li key={`${row.leaf}-${row.site}-${path.field_path}`}>
                      <Link to={`/admin/sites/${row.site}/leaves/${row.leaf}`}>
                        {`${row.title === "" ? t("common.untitled") : row.title} · ${siteName(row.site)} · ${usageLabel(schema, row.content_type, path.schema_path, language)}`}
                      </Link>
                    </li>
                  )),
                )}
              </ul>
            </div>
          )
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

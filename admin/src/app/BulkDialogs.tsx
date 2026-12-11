// The dialogs of a list panel's bulk actions: publish, unpublish and move to the trash, one
// action per item in row order.

import { useEffect, useRef, useState } from "react";
import { useData } from "../data/context";
import { messageArgs } from "../form/messages";
import { runBulk } from "../data/bulk";
import { contentTypeOf, useSchema } from "../data/schema";
import { pickLabel, t, tMessage, useLanguage } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { useToasts } from "../ui/Toast";
import { useAdminRouter } from "./adminRouter";

/** A selected row of the list. */
export interface BulkRow {
  leaf: string;
  title: string;
  content_type: string;
}

function titleOf(row: BulkRow): string {
  return row.title === "" ? t("common.untitled") : row.title;
}

interface PublishEntry {
  row: BulkRow;
  version: number | null;
  problems: readonly string[];
}

/** "Publish {n} items on {site}?": each item with "Ready" or the problems that block it. */
export function BulkPublishDialog({
  open,
  onClose,
  rows,
  site,
  siteName,
}: {
  open: boolean;
  onClose: () => void;
  rows: readonly BulkRow[];
  site: string;
  siteName: string;
}) {
  const data = useData();
  const schema = useSchema();
  const language = useLanguage();
  const toasts = useToasts();
  const [entries, setEntries] = useState<readonly PublishEntry[] | null>(null);
  const [busy, setBusy] = useState(false);

  // The dialog is mounted when it opens, so its state starts empty.
  useEffect(() => {
    if (!open) return undefined;
    // `as boolean`: the cleanup sets it, which the narrowing of TypeScript does not see.
    let active = true as boolean;
    void (async () => {
      const loaded: PublishEntry[] = [];
      for (const row of rows) {
        try {
          const doc = await data.read("leaf_get", { leaf: row.leaf, site });
          const type = schema === null ? null : contentTypeOf(schema, doc.content_type);
          const problems = doc.problems.map((problem) => {
            const first = problem.path.split(/[.[]/)[0] ?? problem.path;
            const field = type?.fields.find((candidate) => candidate.handle === first);
            const label = field === undefined ? problem.path : pickLabel(field.label, language);
            return `${label}: ${tMessage(problem.key, messageArgs(problem.key, problem.args, schema))}`;
          });
          loaded.push({ row, version: doc.version, problems });
        } catch {
          loaded.push({ row, version: null, problems: [t("error.actionFailed")] });
        }
      }
      if (active) setEntries(loaded);
    })();
    return () => {
      active = false;
    };
  }, [open, rows, site, data, schema, language]);

  const ready = (entries ?? []).filter(
    (entry) => entry.problems.length === 0 && entry.version !== null,
  );

  const publish = async () => {
    if (busy) return;
    setBusy(true);
    const result = await runBulk(ready, (entry) =>
      data.dispatch("leaf_publish", {
        leaf: entry.row.leaf,
        site,
        base_version: entry.version ?? 1,
      }),
    );
    setBusy(false);
    const k = result.succeeded.length;
    const n = rows.length;
    toasts.success(
      k === n
        ? t("list.bulkPublish.done", { k })
        : t("list.bulkPublish.partial", { k, n, m: n - k }),
    );
    onClose();
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("list.bulkPublish.title", { n: rows.length, site: siteName })}
    >
      <ul aria-busy={entries === null ? true : undefined} className="flex flex-col gap-2">
        {(entries ?? []).map((entry) => (
          <li key={entry.row.leaf} className="flex flex-col">
            <span className="text-base font-medium text-text">{titleOf(entry.row)}</span>
            {entry.problems.length === 0 ? (
              <span className="text-sm text-success">{t("list.bulkPublish.ready")}</span>
            ) : (
              entry.problems.map((problem) => (
                <span key={problem} className="text-sm text-danger">
                  {problem}
                </span>
              ))
            )}
          </li>
        ))}
      </ul>
      <div className="mt-6 flex justify-end gap-2">
        <Button onClick={onClose}>{t("common.cancel")}</Button>
        <Button
          variant="primary"
          busy={busy}
          disabled={entries === null || ready.length === 0}
          onClick={() => {
            void publish();
          }}
        >
          {t("list.bulkPublish.submit", { k: ready.length })}
        </Button>
      </div>
    </Dialog>
  );
}

/** "Unpublish {n} items on {site}?" with "Unpublish" and "Cancel". */
export function BulkUnpublishDialog({
  open,
  onClose,
  rows,
  site,
  siteName,
}: {
  open: boolean;
  onClose: () => void;
  rows: readonly BulkRow[];
  site: string;
  siteName: string;
}) {
  const data = useData();
  const toasts = useToasts();
  const [busy, setBusy] = useState(false);

  const unpublish = async () => {
    if (busy) return;
    setBusy(true);
    const result = await runBulk(rows, async (row) => {
      const doc = await data.read("leaf_get", { leaf: row.leaf, site });
      return data.dispatch("leaf_unpublish", {
        leaf: row.leaf,
        site,
        base_version: doc.version ?? 1,
      });
    });
    setBusy(false);
    const k = result.succeeded.length;
    toasts.success(
      k === rows.length
        ? t("list.bulkUnpublish.done", { n: k })
        : t("list.bulkUnpublish.partial", { k, n: rows.length }),
    );
    onClose();
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("list.bulkUnpublish.title", { n: rows.length, site: siteName })}
    >
      <div className="mt-2 flex justify-end gap-2">
        <Button onClick={onClose}>{t("common.cancel")}</Button>
        <Button
          variant="primary"
          busy={busy}
          onClick={() => {
            void unpublish();
          }}
        >
          {t("leaf.unpublish")}
        </Button>
      </div>
    </Dialog>
  );
}

/**
 * "Move {n} items to the trash?": items whose subtree is used outside it are listed as "Can't
 * delete" and skipped.
 */
export function BulkTrashDialog({
  open,
  onClose,
  rows,
  groupName,
}: {
  open: boolean;
  onClose: () => void;
  rows: readonly BulkRow[];
  groupName: string;
}) {
  const data = useData();
  const toasts = useToasts();
  const router = useAdminRouter();
  const [usedIn, setUsedIn] = useState<ReadonlyMap<string, number> | null>(null);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return undefined;
    // `as boolean`: the cleanup sets it, which the narrowing of TypeScript does not see.
    let active = true as boolean;
    void (async () => {
      const counts = new Map<string, number>();
      for (const row of rows) {
        try {
          const check = await data.read("leaf_delete_check", { leaf: row.leaf });
          // `total` also counts the usages in leaves the user may not view, which `blocking`
          // leaves out: a row with any usage is skipped.
          counts.set(
            row.leaf,
            Math.max(
              check.total,
              check.blocking.reduce((total, usage) => total + usage.paths.length, 0),
            ),
          );
        } catch {
          counts.set(row.leaf, 0);
        }
      }
      if (active) setUsedIn(counts);
    })();
    return () => {
      active = false;
    };
  }, [open, rows, data]);

  const deletable = rows.filter((row) => (usedIn?.get(row.leaf) ?? 0) === 0);

  const remove = async () => {
    if (busy) return;
    setBusy(true);
    const result = await runBulk(deletable, (row) =>
      data.dispatch("leaf_delete", { leaf: row.leaf }),
    );
    setBusy(false);
    toasts.success(t("list.bulkTrash.done", { k: result.succeeded.length }), {
      label: t("trash.view"),
      onClick: () => {
        void router.navigate("/admin/trash");
      },
    });
    onClose();
  };

  return (
    <AlertDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("list.bulkTrash.title", { n: rows.length })}
      description={t("list.bulkTrash.text", { group: groupName })}
      initialFocus={cancelRef}
      body={
        <ul aria-busy={usedIn === null ? true : undefined} className="flex flex-col gap-2">
          {rows.map((row) => {
            const count = usedIn?.get(row.leaf) ?? 0;
            return (
              <li key={row.leaf} className="flex flex-col">
                <span className="text-base font-medium text-text">{titleOf(row)}</span>
                {count > 0 ? (
                  <span className="text-sm text-danger">
                    {t("list.bulkTrash.skipped", { n: count })}
                  </span>
                ) : null}
              </li>
            );
          })}
        </ul>
      }
    >
      <Button ref={cancelRef} onClick={onClose}>
        {t("common.cancel")}
      </Button>
      <Button
        variant="danger"
        busy={busy}
        disabled={usedIn === null || deletable.length === 0}
        onClick={() => {
          void remove();
        }}
      >
        {t("common.moveToTrash")}
      </Button>
    </AlertDialog>
  );
}

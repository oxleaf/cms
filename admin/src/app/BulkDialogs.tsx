// The dialogs of a list panel's bulk actions: publish, unpublish and move to the trash, one
// action per item in row order.

import { useCallback, useEffect, useRef, useState } from "react";
import { useData } from "../data/context";
import { AdminError } from "../data/errors";
import { messageArgs } from "../form/messages";
import { runBulk } from "../data/bulk";
import { contentTypeOf, useSchema } from "../data/schema";
import { useSessionStore } from "../data/session";
import { pickLabel, t, tMessage, useLanguage } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { useToasts } from "../ui/Toast";
import { afterReadFailure, readFailure, type ReadFailure } from "./actions";
import { useAdminRouter } from "./adminRouter";
import { ReadFailureAlert } from "./ReadFailureAlert";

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
      <div className="mt-6 flex flex-wrap justify-end gap-2">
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
      <div className="mt-2 flex flex-wrap justify-end gap-2">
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
 * delete" and skipped, as are items whose delete check is refused, with the refusal's text. While
 * the delete check of an item failed for a transient reason, it is unknown, not unused, and "Move
 * to trash" waits for "Try again" (admin-architecture 11.1).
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
  const session = useSessionStore();
  const toasts = useToasts();
  const router = useAdminRouter();
  // The blocking usages of each row, or why its check could not be read.
  const [usedIn, setUsedIn] = useState<ReadonlyMap<string, number | ReadFailure> | null>(null);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  /**
   * `known` with the usages of every row it holds no answer for, read one after the other: a
   * refusal is an answer, a transient failure is read again.
   */
  const readUsages = useCallback(
    async (known: ReadonlyMap<string, number | ReadFailure>) => {
      const counts = new Map(known);
      const errors: unknown[] = [];
      for (const row of rows) {
        const held = counts.get(row.leaf);
        if (held !== undefined && (typeof held === "number" || !held.retry)) continue;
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
        } catch (error) {
          errors.push(error);
          counts.set(row.leaf, readFailure(error));
        }
      }
      // A refused permission reads `ctx` again, once for all rows.
      const denied = errors.find(
        (error) => error instanceof AdminError && error.kind === "permission_denied",
      );
      if (denied !== undefined) afterReadFailure(data, session, denied);
      return counts;
    },
    [rows, data, session],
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

  /** "Try again": reads the checks that failed. */
  const retry = async () => {
    const known = usedIn ?? new Map<string, number | ReadFailure>();
    setUsedIn(null);
    setUsedIn(await readUsages(known));
  };

  // The first transient failure: the alert with "Try again" that the action waits for.
  const transient = rows
    .map((row) => usedIn?.get(row.leaf))
    .find((held): held is ReadFailure => typeof held === "object" && held.retry);
  const unknown = transient !== undefined;
  const deletable = rows.filter((row) => usedIn?.get(row.leaf) === 0);

  const remove = async () => {
    if (busy) return;
    setBusy(true);
    const result = await runBulk(deletable, (row) =>
      data.dispatch("leaf_delete", { leaf: row.leaf }),
    );
    setBusy(false);
    // A failure never looks like success (11.1): the toast counts the moved rows only.
    if (result.succeeded.length > 0) {
      toasts.success(t("list.bulkTrash.done", { k: result.succeeded.length }), {
        label: t("trash.view"),
        onClick: () => {
          void router.navigate("/admin/trash");
        },
      });
    }
    if (result.failed.length > 0) toasts.error(t("error.actionFailed"));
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
        <div className="flex flex-col gap-3">
          <ul aria-busy={usedIn === null ? true : undefined} className="flex flex-col gap-2">
            {rows.map((row) => {
              const count = usedIn?.get(row.leaf);
              return (
                <li key={row.leaf} className="flex flex-col">
                  <span className="text-base font-medium text-text">{titleOf(row)}</span>
                  {typeof count === "number" && count > 0 ? (
                    <span className="text-sm text-danger">
                      {t("list.bulkTrash.skipped", { n: count })}
                    </span>
                  ) : typeof count === "object" && !count.retry ? (
                    <span className="text-sm text-danger">{count.text}</span>
                  ) : null}
                </li>
              );
            })}
          </ul>
          {transient === undefined ? null : (
            <ReadFailureAlert
              failure={transient}
              onRetry={() => {
                void retry();
              }}
            />
          )}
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

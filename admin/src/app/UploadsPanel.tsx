import { clsx } from "clsx";
import { useSchema } from "../data/schema";
import { messageArgs } from "../form/messages";
import { t, tMessage } from "../i18n";
import { Button } from "../ui/Button";
import { ProgressBar } from "../ui/ProgressBar";
import type { UploadQueue, UploadRow } from "./uploads";

/** The text of a row's failure: its problem, or the generic message. */
function failureText(row: UploadRow, schema: ReturnType<typeof useSchema>): string {
  if (row.problem === null) return t("assets.uploadFailed");
  return tMessage(row.problem.key, messageArgs(row.problem.key, row.problem.args, schema));
}

/**
 * The region "Uploads": every file with its name, a progress bar named after it and its state,
 * the failure or the new name below it, "Try again" on a failed row, "Clear finished" and "Close".
 * Nothing renders while the queue is empty.
 */
export function UploadsPanel({
  queue,
  rows,
  floating = false,
}: {
  queue: UploadQueue;
  rows: readonly UploadRow[];
  /** Fixed at the bottom of the window where the screen starts, clear of the sidebar. */
  floating?: boolean;
}) {
  const schema = useSchema();
  if (rows.length === 0) return null;
  const done = rows.filter((row) => row.state === "done").length;
  return (
    <section
      aria-label={t("assets.uploads")}
      className={clsx(
        "flex w-80 max-w-[calc(100vw-2rem)] flex-col gap-2 border border-border-default bg-surface-raised p-3 text-text shadow-overlay",
        floating ? "fixed bottom-4 z-20" : "",
      )}
      role="region"
    >
      <h2 className="text-base font-semibold">
        {t("assets.uploads.heading", { done, total: rows.length })}
      </h2>
      <ul className="flex max-h-64 flex-col gap-2 overflow-y-auto">
        {rows.map((row) => (
          <li key={row.id} className="flex flex-col gap-1">
            <div className="flex items-center justify-between gap-2 text-sm">
              <span className="truncate font-medium">{row.file.name}</span>
              <span className={row.state === "failed" ? "text-danger" : "text-muted"}>
                {t(`assets.uploads.state.${row.state}`)}
              </span>
            </div>
            <ProgressBar
              label={row.file.name}
              value={row.state === "failed" ? null : row.progress}
            />
            {row.state === "failed" ? (
              <div className="flex items-center justify-between gap-2">
                <span className="text-sm text-danger">{failureText(row, schema)}</span>
                <Button
                  variant="ghost"
                  onClick={() => {
                    queue.retry(row.id);
                  }}
                >
                  {t("common.tryAgain")}
                </Button>
              </div>
            ) : null}
            {row.renamedTo === null ? null : (
              <span className="text-sm text-muted">
                {t("assets.uploads.renamed", { name: row.renamedTo })}
              </span>
            )}
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap justify-end gap-2">
        <Button
          variant="ghost"
          onClick={() => {
            queue.clearFinished();
          }}
        >
          {t("assets.clearFinished")}
        </Button>
        <Button
          variant="ghost"
          onClick={() => {
            queue.close();
          }}
        >
          {t("common.close")}
        </Button>
      </div>
    </section>
  );
}

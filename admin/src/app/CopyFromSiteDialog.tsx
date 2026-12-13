import { useId, useState } from "react";
import type { AdminData } from "../data/client";
import { AdminError } from "../data/errors";
import { siteOf, type SchemaDescription } from "../data/schema";
import { t } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { ProgressBar } from "../ui/ProgressBar";
import { RadioGroup } from "../ui/RadioGroup";
import { Select } from "../ui/Select";

type Phase =
  | { kind: "form" }
  | { kind: "running" }
  | { kind: "done"; fields: number; blocks: number }
  | { kind: "failed" };

/**
 * "Copy content from another site": `TranslateLeaf` into the current site's working draft, from a
 * source site and with "only empty fields" or "all translatable fields". A dirty form must be saved
 * first. The copy runs as the user's own write, so the form takes the new draft behind the result
 * without the toast of someone else's save.
 */
export function CopyFromSiteDialog({
  open,
  leaf,
  site,
  sources,
  baseVersion,
  dirty,
  data,
  schema,
  onClose,
  onStale,
  ownWrite,
}: {
  open: boolean;
  leaf: string;
  site: string;
  /** The sites to copy from, in group order. */
  sources: readonly string[];
  baseVersion: number | null;
  dirty: boolean;
  data: AdminData;
  schema: SchemaDescription;
  onClose: () => void;
  onStale: (error: AdminError) => void;
  /** Runs the copy as the user's own write of the working draft (`LeafConflict.ownWrite`). */
  ownWrite: <T>(write: () => Promise<T>, versionOf: (result: T) => number | null) => Promise<T>;
}) {
  const [source, setSource] = useState(sources[0] ?? "");
  const [mode, setMode] = useState<"fill_empty" | "replace">("fill_empty");
  const [phase, setPhase] = useState<Phase>({ kind: "form" });
  const [wasOpen, setWasOpen] = useState(open);
  const reasonId = useId();
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setSource(sources[0] ?? "");
      setMode("fill_empty");
      setPhase({ kind: "form" });
    }
  }
  const sourceName = siteOf(schema, source)?.site.name ?? source;

  const copy = async () => {
    setPhase({ kind: "running" });
    try {
      const output = await ownWrite(
        () =>
          data.dispatch("leaf_translate", {
            leaf,
            site,
            source,
            mode,
            base_version: baseVersion ?? 0,
          }) as Promise<{
            fields_copied?: number;
            blocks_added?: number;
            changed?: boolean;
            version?: number;
          }>,
        (result) =>
          result.changed === true && typeof result.version === "number" ? result.version : null,
      );
      setPhase({
        kind: "done",
        fields: output.fields_copied ?? 0,
        blocks: output.blocks_added ?? 0,
      });
    } catch (error) {
      if (error instanceof AdminError && error.kind === "stale_version") {
        onClose();
        onStale(error);
        return;
      }
      setPhase({ kind: "failed" });
    }
  };

  const close = () => {
    if (phase.kind !== "running") onClose();
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) close();
      }}
      title={t("copy.title")}
    >
      {phase.kind === "running" ? (
        <div className="flex flex-col gap-2">
          <p className="text-base text-text">{t("copy.running", { site: sourceName })}</p>
          <ProgressBar label={t("copy.running", { site: sourceName })} value={null} />
        </div>
      ) : phase.kind === "done" ? (
        <div className="flex flex-col gap-4">
          <p className="text-base text-text">
            {t("copy.result", { f: phase.fields, b: phase.blocks, site: sourceName })}
          </p>
          <div className="flex justify-end">
            <Button variant="primary" onClick={close}>
              {t("common.close")}
            </Button>
          </div>
        </div>
      ) : phase.kind === "failed" ? (
        <div className="flex flex-col gap-4">
          <p role="alert" className="text-base text-danger">
            {t("copy.failed")}
          </p>
          <div className="flex flex-wrap justify-end gap-2">
            <Button onClick={close}>{t("common.close")}</Button>
            <Button
              variant="primary"
              onClick={() => {
                void copy();
              }}
            >
              {t("common.tryAgain")}
            </Button>
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          <Select
            label={t("copy.source")}
            value={source}
            onValueChange={setSource}
            options={sources.map((entry) => ({
              value: entry,
              label: siteOf(schema, entry)?.site.name ?? entry,
            }))}
          />
          <RadioGroup
            label={t("copy.what")}
            value={mode}
            onValueChange={setMode}
            options={[
              { value: "fill_empty", label: t("copy.fillEmpty") },
              { value: "replace", label: t("copy.replace") },
            ]}
          />
          <div className="flex flex-wrap items-center justify-end gap-2">
            {dirty ? (
              <span id={reasonId} className="text-sm text-muted">
                {t("copy.saveFirst")}
              </span>
            ) : null}
            <Button onClick={close}>{t("common.cancel")}</Button>
            <Button
              variant="primary"
              aria-disabled={dirty || source === "" ? true : undefined}
              aria-describedby={dirty ? reasonId : undefined}
              onClick={() => {
                if (!dirty && source !== "") void copy();
              }}
            >
              {t("copy.submit")}
            </Button>
          </div>
        </div>
      )}
    </Dialog>
  );
}

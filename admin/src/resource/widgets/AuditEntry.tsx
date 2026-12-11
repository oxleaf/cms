// `audit_entry`: one audit entry in a slide-over, read with `audit_get` when it opens. It shows the
// entry's fields, the changed fields of a content change with the link to the revision compare
// view, or, for an extension's code, the members of `details`. It has no edit or delete control.

import { useEffect, useState } from "react";
import { useData } from "../../data/context";
import { useSchema, type SchemaDescription } from "../../data/schema";
import { currentLanguage, pickLabel, t, tEnum } from "../../i18n";
import { formatDateTime } from "../../i18n/format";
import { Dialog } from "../../ui/Dialog";
import { InlineError } from "../../ui/InlineError";
import { Link } from "../../ui/Link";
import { useDescription, useTimeZone } from "../context";
import { str } from "../refs";
import { actorText, labelText, siteName } from "../texts";

type Entry = Readonly<Record<string, unknown>>;

function text(value: unknown): string {
  return str(value);
}

/** A key of `details` as a label: `previous_price` → "Previous price". */
export function humanize(key: string): string {
  const words = key.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** A value of `details` as text: a scalar as it is, anything else as compact JSON. */
export function detailText(value: unknown): string {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return JSON.stringify(value);
}

/** The label of a changed field: the first field with that handle in the schema description. */
function fieldLabel(schema: SchemaDescription | null, handle: string): string {
  for (const type of schema?.schema.content_types ?? []) {
    const field = type.fields.find((candidate) => candidate.handle === handle);
    if (field !== undefined) return pickLabel(field.label, currentLanguage());
  }
  return humanize(handle);
}

/** Whether an audit code is one of Oxleaf's own. */
function isCoreCode(code: string): boolean {
  return !code.includes(".");
}

/** The slide-over of one audit entry. */
export function AuditEntryPanel({
  seq,
  open,
  onOpenChange,
}: {
  seq: unknown;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const data = useData();
  const schema = useSchema();
  const description = useDescription();
  const zone = useTimeZone();
  const [loaded, setLoaded] = useState<{
    seq: unknown;
    entry: Entry | null;
    failed: boolean;
  } | null>(null);
  useEffect(() => {
    if (!open) return undefined;
    let live = true;
    data.readByName("audit_get", { seq }).then(
      (output) => {
        if (live) setLoaded({ seq, entry: output as Entry, failed: false });
      },
      () => {
        if (live) setLoaded({ seq, entry: null, failed: true });
      },
    );
    return () => {
      live = false;
    };
  }, [data, seq, open]);
  const current = loaded !== null && loaded.seq === seq ? loaded : null;
  const entry = current?.entry ?? null;
  const failed = current?.failed ?? false;

  const code = text(entry?.["code"]);
  const details = (entry?.["details"] ?? {}) as Record<string, unknown>;
  const target = (entry?.["target"] ?? {}) as Record<string, unknown>;
  const site = text(entry?.["site"]);
  const changed = Array.isArray(details["changed_fields"])
    ? (details["changed_fields"] as unknown[]).filter(
        (field): field is string => typeof field === "string",
      )
    : [];
  const revision = details["revision"];
  const previous = details["previous_revision"];
  const compare =
    isCoreCode(code) &&
    (typeof revision === "number" || typeof revision === "string") &&
    (typeof previous === "number" || typeof previous === "string") &&
    site !== ""
      ? `/admin/sites/${site}/leaves/${text(target["id"])}/revisions/${String(revision)}?compare=${String(previous)}`
      : null;
  const rows: [string, string][] =
    entry === null
      ? []
      : [
          [
            t("audit.col.time"),
            entry["at"] === undefined ? "" : formatDateTime(text(entry["at"]), zone),
          ],
          [t("audit.col.actor"), actorText(entry["actor"], description).text],
          [t("audit.col.source"), tEnum("source", text(entry["source"]))],
          [t("audit.col.action"), labelText("audit_code", code, description, schema)],
          [t("audit.col.item"), text(target["label"])],
          [t("audit.col.site"), site === "" ? t("common.dash") : siteName(schema, site)],
        ];
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={t("audit.singular")} variant="sheet">
      {failed ? <InlineError>{t("error.load")}</InlineError> : null}
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2">
        {rows.map(([term, value]) => (
          <div key={term} className="contents">
            <dt className="text-muted">{term}</dt>
            <dd>{value}</dd>
          </div>
        ))}
        {entry !== null && !isCoreCode(code)
          ? Object.entries(details).map(([key, value]) => (
              <div key={key} className="contents">
                <dt className="text-muted">{humanize(key)}</dt>
                <dd>{detailText(value)}</dd>
              </div>
            ))
          : null}
      </dl>
      {isCoreCode(code) && changed.length > 0 ? (
        <section className="mt-4">
          <h3 className="font-medium">{t("resource.changedFields")}</h3>
          <ul>
            {changed.map((field) => (
              <li key={field}>{fieldLabel(schema, field)}</li>
            ))}
          </ul>
        </section>
      ) : null}
      {compare === null ? null : (
        <p className="mt-4">
          <Link to={compare}>{t("resource.compare")}</Link>
        </p>
      )}
    </Dialog>
  );
}

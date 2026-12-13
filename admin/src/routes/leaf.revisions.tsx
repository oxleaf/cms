import { ActionBar } from "../app/ActionBar";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useAdminRouter } from "../app/adminRouter";
import { failureHandler } from "../app/failure";
import { accessOf, holds, type LeafDoc } from "../app/leafDoc";
import { ScreenHeading } from "../app/ScreenHeading";
import type { ViewProps } from "../app/views";
import { useData } from "../data/context";
import type { ReadRevisionListOutput } from "../data/contract.gen";
import { siteOf, useSchema, type SchemaDescription } from "../data/schema";
import { useSessionStore } from "../data/session";
import type { FieldDiff } from "../form/compare";
import { createRefStore, type RefSeed } from "../form/refs";
import type { Fields } from "../form/types";
import { t, tEnum, useLanguage, type Language } from "../i18n";
import { formatDateTime } from "../i18n/format";
import { actorName as nameOf } from "../state/conflict";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { InlineError } from "../ui/InlineError";
import { Link } from "../ui/Link";
import { Select } from "../ui/Select";
import { SwitchControl } from "../ui/SwitchControl";
import { useToasts } from "../ui/Toast";

type Revision = ReadRevisionListOutput.RevisionRow;
type Compare = typeof import("../form/compare").compareDocuments;
type Part = { op: "equal" | "del" | "ins"; text: string };

/** A side of the compare view as the loader returns it: a revision, or a leaf's document. */
interface SideDoc {
  number?: number;
  variant?: "draft" | "live";
  fields?: Fields | null;
}

function sideOf(value: unknown): SideDoc | null {
  if (typeof value !== "object" || value === null) return null;
  const side: SideDoc = value;
  return side;
}

function refSeedOf(value: unknown): RefSeed {
  return typeof value === "object" && value !== null ? value : {};
}

/** The revision number a side shows in the header. */
function numberOf(side: SideDoc | null, doc: LeafDoc): number | null {
  if (side === null) return null;
  if (typeof side.number === "number") return side.number;
  if (side.variant === "live") return doc.live?.revision ?? null;
  return doc.draft?.revision ?? null;
}

/**
 * "#{n} · {event}", with "Restored from #{m}", "Copied from {site}" and "Updated from {site}" (a save
 * on another site that reached this one: a shared field, or the site this site follows).
 */
function eventText(revision: Revision, schema: SchemaDescription): string {
  const detail = revision.detail;
  let event = tEnum("revision.event", revision.event);
  if (revision.event === "restored" && typeof detail["from_revision"] === "number") {
    event = t("revisions.restoredFrom", { m: detail["from_revision"] });
  } else if (revision.event === "copied" && typeof detail["from_site"] === "string") {
    const site = detail["from_site"];
    event = t("revisions.copiedFrom", { site: siteOf(schema, site)?.site.name ?? site });
  } else if (revision.event === "updated" && typeof detail["synced_from"] === "string") {
    const site = detail["synced_from"];
    event = t("revisions.event.updatedFrom", { site: siteOf(schema, site)?.site.name ?? site });
  }
  return t("revisions.item", { n: revision.number, event });
}

function Parts({ parts, keep }: { parts: readonly Part[]; keep: "del" | "ins" }) {
  return parts.map((part, index) => {
    const key = String(index);
    if (part.op === "equal") return <span key={key}>{part.text}</span>;
    if (part.op !== keep) return null;
    return keep === "del" ? <del key={key}>{part.text}</del> : <ins key={key}>{part.text}</ins>;
  });
}

const MARKERS = {
  added: "revisions.marker.added",
  removed: "revisions.marker.removed",
  moved: "revisions.marker.moved",
  changed: "revisions.marker.changed",
} as const;

/** The rows of one field's diff: one row, or a heading row and one row per block or nested field. */
function DiffRows({ diff }: { diff: FieldDiff }): ReactNode {
  if (diff.kind === "text") {
    return (
      <tr className="border-t border-border-default align-top">
        <th scope="row" className="py-2 pr-3 text-left font-medium">
          {diff.label}
        </th>
        <td className="py-2 pr-3 whitespace-pre-wrap">
          <Parts parts={diff.parts} keep="del" />
        </td>
        <td className="py-2 whitespace-pre-wrap">
          <Parts parts={diff.parts} keep="ins" />
        </td>
      </tr>
    );
  }
  if (diff.kind === "value") {
    return (
      <tr className="border-t border-border-default align-top">
        <th scope="row" className="py-2 pr-3 text-left font-medium">
          {diff.label}
        </th>
        <td className="py-2 pr-3">{diff.from}</td>
        <td className="py-2">{diff.to}</td>
      </tr>
    );
  }
  const header = (
    <tr className="border-t border-border-default">
      <th scope="rowgroup" colSpan={3} className="py-2 text-left font-medium">
        {diff.label}
      </th>
    </tr>
  );
  if (diff.kind === "group") {
    return (
      <>
        {header}
        {diff.fields.map((nested) => (
          <DiffRows key={nested.label} diff={nested} />
        ))}
      </>
    );
  }
  return (
    <>
      {header}
      {diff.rows.map((row, index) => {
        const marker = row.marker === "same" ? "" : t(MARKERS[row.marker]);
        const text = t("revisions.blockRow", { block: row.block, summary: row.summary });
        const old =
          row.fromSummary === undefined
            ? text
            : t("revisions.blockRow", { block: row.block, summary: row.fromSummary });
        return (
          <tr key={`${row.block}-${String(index)}`} className="align-top">
            <td className="py-1 pr-3 pl-4 text-sm text-muted">{marker}</td>
            <td className="py-1 pr-3 whitespace-pre-wrap">
              {row.marker === "added" ? null : row.parts === undefined ? (
                old
              ) : (
                <>
                  {`${row.block}: `}
                  <Parts parts={row.parts} keep="del" />
                </>
              )}
            </td>
            <td className="py-1 whitespace-pre-wrap">
              {row.marker === "removed" ? null : row.parts === undefined ? (
                text
              ) : (
                <>
                  {`${row.block}: `}
                  <Parts parts={row.parts} keep="ins" />
                </>
              )}
            </td>
          </tr>
        );
      })}
    </>
  );
}

/** The compare view: computed in the browser from the two documents of the screen's props. */
function CompareView({
  from,
  to,
  doc,
  schema,
  refs,
  language,
}: {
  from: SideDoc | null;
  to: SideDoc | null;
  doc: LeafDoc;
  schema: SchemaDescription;
  refs: RefSeed;
  language: Language;
}) {
  const [compare, setCompare] = useState<{ run: Compare } | null>(null);
  const [failed, setFailed] = useState(false);
  const [onlyChanged, setOnlyChanged] = useState(true);
  const switchId = useId();
  useEffect(() => {
    let alive = true;
    import("../form/compare")
      .then((module) => {
        if (alive) setCompare({ run: module.compareDocuments });
      })
      .catch(() => {
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
    };
  }, []);
  if (from === null || from.fields === null || from.fields === undefined) {
    return <p className="text-base text-muted">{t("revisions.only")}</p>;
  }
  if (failed) return <InlineError>{t("error.load")}</InlineError>;
  if (compare === null || to === null) return <div aria-busy="true" />;
  const entries = compare.run(
    from.fields,
    to.fields ?? {},
    schema,
    doc.content_type,
    createRefStore(refs),
    language,
  );
  const shown = onlyChanged ? entries.filter((entry) => entry.changed) : entries;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <SwitchControl id={switchId} checked={onlyChanged} onCheckedChange={setOnlyChanged} />
        <label htmlFor={switchId} className="text-base text-text">
          {t("revisions.onlyChanged")}
        </label>
      </div>
      {shown.length === 0 ? (
        <p className="text-base text-muted">{t("revisions.noChanges")}</p>
      ) : (
        <table aria-label={t("revisions.compare")} className="w-full text-base text-text">
          <thead>
            <tr className="text-left text-sm text-muted">
              <th scope="col" className="py-1 pr-3 font-medium">
                {t("revisions.field")}
              </th>
              <th scope="col" className="py-1 pr-3 font-medium">
                {t("revisions.old")}
              </th>
              <th scope="col" className="py-1 font-medium">
                {t("revisions.new")}
              </th>
            </tr>
          </thead>
          <tbody>
            {shown.map((entry) => (
              <DiffRows key={entry.field} diff={entry.diff} />
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

/**
 * The view `leaf.revisions`: the revisions of a leaf on a site, newest first, the compare view of
 * two of them, and "Restore revision #{n}" for users who may edit there.
 */
export default function View({ props }: ViewProps) {
  const schema = useSchema();
  const router = useAdminRouter();
  const screen = router.useScreen();
  const data = useData();
  const toasts = useToasts();
  const sessionStore = useSessionStore();
  const language = useLanguage();
  const [restoring, setRestoring] = useState(false);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const doc = props["leaf"] as LeafDoc | undefined;
  if (doc === undefined || schema === null) {
    return <section data-view="leaf.revisions" data-loaded="no" />;
  }
  const site = screen.params["site"] ?? doc.site;
  const siteName = siteOf(schema, site)?.site.name ?? site;
  const list = (props["revisions"] ?? { items: [] }) as ReadRevisionListOutput.Root;
  const revisions = list.items;
  const from = sideOf(props["from"]);
  const to = sideOf(props["to"]);
  const fromNumber = numberOf(from, doc);
  const toNumber = numberOf(to, doc);
  const access = accessOf(props);
  const title = doc.title === "" ? t("common.untitled") : doc.title;
  const base = `/admin/sites/${site}/leaves/${doc.leaf}/revisions`;
  const selected = screen.params["n"];
  const compareQuery = screen.query["compare"];
  const target = revisions.find((revision) => revision.number === toNumber);
  const mayRestore = holds(access, site, "edit") && target !== undefined && !target.is_draft;

  const options = [
    ...revisions.map((revision) => ({
      value: String(revision.number),
      label: t("revisions.revision", { n: revision.number }),
    })),
    ...(doc.live === null ? [] : [{ value: "live", label: t("revisions.live") }]),
    { value: "draft", label: t("revisions.draft") },
  ];
  const fromValue =
    compareQuery ??
    (from === null
      ? ""
      : typeof from.number === "number"
        ? String(from.number)
        : from.variant === "live"
          ? "live"
          : "draft");
  const toValue = selected ?? "draft";

  const restore = async () => {
    if (target === undefined) return;
    setBusy(true);
    try {
      await data.dispatch("revision_restore", {
        leaf: doc.leaf,
        site,
        revision: target.number,
        base_version: doc.version ?? 0,
      });
    } catch (error) {
      setBusy(false);
      setRestoring(false);
      // A draft saved since the screen loaded reads the screen again, so the list shows it and
      // the restore can run again on the new version.
      failureHandler(toasts, null, data, sessionStore, () => router.reload())(error);
      return;
    }
    setBusy(false);
    setRestoring(false);
    toasts.success(t("revisions.restored", { n: target.number }));
    await router.navigate(`/admin/sites/${site}/leaves/${doc.leaf}`);
  };

  return (
    <section data-view="leaf.revisions" data-loaded="yes" className="flex flex-col gap-4">
      <ActionBar>
        <ScreenHeading title={t("revisions.title", { title })} />
      </ActionBar>
      <div className="flex flex-col gap-6 lg:flex-row">
        <ol aria-label={t("revisions.list")} className="flex w-full flex-col gap-2 lg:w-80">
          {revisions.map((revision) => {
            const current = revision.number === toNumber;
            return (
              <li
                key={revision.id}
                className="flex flex-col gap-0.5 rounded-md border border-border-default p-2"
              >
                <Link
                  to={`${base}/${String(revision.number)}`}
                  aria-current={current ? "true" : undefined}
                >
                  {eventText(revision, schema)}
                </Link>
                <span className="text-sm text-muted">{formatDateTime(revision.at)}</span>
                <span className="text-sm text-text">{nameOf(revision.actor)}</span>
                <span className="flex flex-wrap gap-2 text-xs text-muted">
                  <span>{tEnum("source", revision.source)}</span>
                  {revision.is_live ? <span>{t("revisions.live")}</span> : null}
                  {revision.is_draft ? <span>{t("revisions.draft")}</span> : null}
                  {revision.is_scheduled ? <span>{t("revisions.scheduled")}</span> : null}
                </span>
              </li>
            );
          })}
        </ol>
        <div className="flex min-w-0 flex-1 flex-col gap-4">
          {fromNumber === null || toNumber === null ? null : (
            <h2 className="text-lg font-semibold text-text">
              {t("revisions.comparing", { from: fromNumber, to: toNumber })}
            </h2>
          )}
          <div className="flex flex-wrap items-end gap-4">
            <Select
              label={t("revisions.from")}
              value={fromValue}
              options={options}
              onValueChange={(value) => {
                const path = selected === undefined ? base : `${base}/${selected}`;
                void router.navigate(`${path}?compare=${value}`, { replace: true });
              }}
            />
            <Select
              label={t("revisions.to")}
              value={toValue}
              options={options}
              onValueChange={(value) => {
                const number = value === "live" ? doc.live?.revision : Number(value);
                const path =
                  value === "draft" || number === undefined || Number.isNaN(number)
                    ? base
                    : `${base}/${String(number)}`;
                void router.navigate(
                  compareQuery === undefined ? path : `${path}?compare=${compareQuery}`,
                );
              }}
            />
            {mayRestore ? (
              <Button
                onClick={() => {
                  setRestoring(true);
                }}
              >
                {t("revisions.restore", { n: target.number })}
              </Button>
            ) : null}
          </div>
          <CompareView
            from={from}
            to={to}
            doc={doc}
            schema={schema}
            refs={refSeedOf(props["refs"])}
            language={language}
          />
        </div>
      </div>
      {mayRestore ? (
        <AlertDialog
          open={restoring}
          onOpenChange={(open) => {
            if (!open && !busy) setRestoring(false);
          }}
          title={t("revisions.restoreTitle", { n: target.number })}
          description={t("revisions.restoreText", { site: siteName, n: target.number })}
          initialFocus={cancelRef}
        >
          <Button
            ref={cancelRef}
            onClick={() => {
              setRestoring(false);
            }}
          >
            {t("common.cancel")}
          </Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              void restore();
            }}
          >
            {t("revisions.restoreConfirm")}
          </Button>
        </AlertDialog>
      ) : null}
    </section>
  );
}

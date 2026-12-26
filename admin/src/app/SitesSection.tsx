// A leaf on the sites of its group: the section "Sites" of the Details aside, with a switch per site
// for publishers, and the dialogs that enable and disable the leaf on a site.

import { clsx } from "clsx";
import { Globe } from "lucide-react";
import { useId, useRef, useState } from "react";
import type { AdminData } from "../data/client";
import { siteOf, type SchemaDescription } from "../data/schema";
import { t } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { DialogActions } from "../ui/DialogActions";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import { RadioGroup } from "../ui/RadioGroup";
import { Select } from "../ui/Select";
import { StatusBadge } from "../ui/StatusBadge";
import { SwitchControl } from "../ui/SwitchControl";
import type { Toasts } from "../ui/Toast";
import { followStateOf } from "../form/follow";
import { DetailsSection } from "./DetailsSection";
import { holds, type LeafAccess, type LeafDoc } from "./leafDoc";

function siteName(schema: SchemaDescription, site: string): string {
  return siteOf(schema, site)?.site.name ?? site;
}

/** The sites of the group where the leaf has a document the user may view, except `but`. */
export function sourceSites(doc: LeafDoc, access: LeafAccess, but: string): string[] {
  return doc.localizations
    .filter(
      (entry) => entry.site !== but && entry.state !== "absent" && access[entry.site] !== undefined,
    )
    .map((entry) => entry.site);
}

/** What an enable or disable reports to the screen. */
export interface SiteSwitchOptions {
  doc: LeafDoc;
  title: string;
  data: AdminData;
  toasts: Toasts;
  schema: SchemaDescription;
  /** A failed action, for the screen's error handling. */
  onError: (error: unknown) => void;
}

/** Enables the leaf on a site where it has a document (no dialog). */
export async function enableKept(options: SiteSwitchOptions, site: string): Promise<boolean> {
  try {
    await options.data.dispatch("leaf_enable", { leaf: options.doc.leaf, site });
  } catch (error) {
    options.onError(error);
    return false;
  }
  options.toasts.success(
    t("sites.enabled", { title: options.title, site: siteName(options.schema, site) }),
  );
  return true;
}

/**
 * "Enable {title} on {site}" for a site without a document: start from a copy of another site (the
 * default; a select when several have a document) or empty.
 */
export function EnableDialog({
  open,
  site,
  sources,
  options,
  onClose,
  finalFocus,
}: {
  open: boolean;
  site: string;
  /** The sites with a document to copy from, in group order. */
  sources: readonly string[];
  options: SiteSwitchOptions;
  onClose: () => void;
  finalFocus?: () => HTMLElement | null;
}) {
  const { schema } = options;
  const [start, setStart] = useState<"copy" | "empty">(sources.length > 0 ? "copy" : "empty");
  // On a site that follows another, the followed site is the default source when it has a document.
  const followed = siteOf(schema, site)?.site.follows ?? null;
  const [source, setSource] = useState(
    followed !== null && sources.includes(followed) ? followed : (sources[0] ?? ""),
  );
  const [busy, setBusy] = useState(false);
  const enable = async () => {
    setBusy(true);
    try {
      await options.data.dispatch("leaf_enable", {
        leaf: options.doc.leaf,
        site,
        start_from: start,
        ...(start === "copy" && source !== "" ? { source } : {}),
      });
    } catch (error) {
      setBusy(false);
      options.onError(error);
      return;
    }
    setBusy(false);
    options.toasts.success(
      t("sites.enabledDraft", { title: options.title, site: siteName(schema, site) }),
    );
    onClose();
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onClose();
      }}
      title={t("sites.enable.title", { title: options.title, site: siteName(schema, site) })}
      {...(finalFocus === undefined ? {} : { finalFocus })}
    >
      <div className="flex flex-col gap-4">
        <RadioGroup
          label={t("sites.enable.startFrom")}
          value={start}
          onValueChange={setStart}
          options={[
            ...(sources.length > 0
              ? [
                  {
                    value: "copy" as const,
                    label: t("sites.enable.copy", {
                      site: siteName(schema, sources.length > 1 ? source : (sources[0] ?? "")),
                    }),
                  },
                ]
              : []),
            { value: "empty" as const, label: t("sites.enable.empty") },
          ]}
        />
        {start === "copy" && sources.length > 1 ? (
          <Select
            label={t("sites.enable.source")}
            value={source}
            onValueChange={setSource}
            options={sources.map((entry) => ({ value: entry, label: siteName(schema, entry) }))}
          />
        ) : null}
        <DialogActions>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              void enable();
            }}
          >
            {t("sites.enable.confirm")}
          </Button>
        </DialogActions>
      </div>
    </Dialog>
  );
}

/**
 * "Disable {title} on {site}?": the leaf and its descendants answer 404 there; content is kept.
 * `saveFirst`: the site is the current one and the form has unsaved changes, which the disabled
 * state would drop, so "Disable" is disabled with "Save your changes first." (as "Copy" is, UX 5.15).
 */
function DisableDialog({
  open,
  site,
  options,
  onClose,
  switchId,
  saveFirst,
}: {
  open: boolean;
  site: string;
  options: SiteSwitchOptions;
  onClose: () => void;
  switchId: string;
  saveFirst: boolean;
}) {
  const cancelRef = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const reasonId = useId();
  const name = siteName(options.schema, site);
  const disable = async () => {
    setBusy(true);
    try {
      await options.data.dispatch("leaf_disable", { leaf: options.doc.leaf, site });
    } catch (error) {
      options.onError(error);
    }
    setBusy(false);
    onClose();
  };
  return (
    <AlertDialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onClose();
      }}
      title={t("sites.disable.title", { title: options.title, site: name })}
      description={t("sites.disable.text", { title: options.title, site: name })}
      initialFocus={cancelRef}
      finalFocus={() => document.getElementById(switchId)}
    >
      {saveFirst ? (
        <span id={reasonId} className="self-center text-sm text-muted">
          {t("copy.saveFirst")}
        </span>
      ) : null}
      <Button ref={cancelRef} onClick={onClose}>
        {t("common.cancel")}
      </Button>
      <Button
        variant="danger"
        busy={busy}
        aria-disabled={saveFirst ? true : undefined}
        aria-describedby={saveFirst ? reasonId : undefined}
        onClick={() => {
          if (!saveFirst) void disable();
        }}
      >
        {t("sites.disable.confirm")}
      </Button>
    </AlertDialog>
  );
}

function switchIdOf(site: string): string {
  return `leaf-site-switch-${site}`;
}

/**
 * The list "Sites": per site of the group the user may view, its name and locale, the status
 * there, "Current" or a link to that version, and for publishers there a switch "Enabled on
 * {site}".
 */
export function SitesSection({
  site,
  access,
  hasProblems,
  dirty,
  options,
}: {
  site: string;
  access: LeafAccess;
  /** The current site's draft has problems that block publishing. */
  hasProblems: boolean;
  /** The current site's form has unsaved changes. */
  dirty: boolean;
  options: SiteSwitchOptions;
}) {
  const { doc, schema } = options;
  const [disabling, setDisabling] = useState<{ site: string; open: boolean }>({
    site,
    open: false,
  });
  const [enabling, setEnabling] = useState<string | null>(null);
  const rows = doc.localizations.filter((entry) => access[entry.site] !== undefined);
  const untranslated = followStateOf(doc.follows)?.untranslated.length ?? 0;
  return (
    <DetailsSection title={t("sites.title")} headingId="leaf-sites-heading" data-section="sites">
      <ul aria-labelledby="leaf-sites-heading" className="flex flex-col">
        {rows.map((entry) => {
          const place = siteOf(schema, entry.site);
          const name = place?.site.name ?? entry.site;
          const locale = place?.site.locale ?? "";
          const enabled = entry.state === "enabled";
          const id = switchIdOf(entry.site);
          const followed = place?.site.follows ?? null;
          const current = entry.site === site;
          return (
            <li
              key={entry.site}
              className="flex flex-col gap-1 border-b border-border-default py-3 first:pt-0 last:border-b-0 last:pb-0"
            >
              <div className="flex items-center gap-2">
                <span className="text-muted">
                  <Icon icon={Globe} name="globe" />
                </span>
                <span className={clsx("text-base text-text", current && "font-medium")}>
                  {t("sites.siteLocale", { site: name, locale })}
                </span>
                {current && hasProblems ? (
                  <span className="text-xs text-danger">{t("field.hasProblems")}</span>
                ) : null}
                <span className="ml-auto">
                  <StatusBadge status={entry.state === "absent" ? "disabled" : entry.status} />
                </span>
              </div>
              {followed === null ? null : (
                <span className="pl-6 text-sm text-muted">
                  {t("sites.follows", { site: siteName(schema, followed) })}
                </span>
              )}
              {current && untranslated > 0 ? (
                <span className="pl-6 text-sm text-muted">
                  {t("sites.untranslated", { n: untranslated })}
                </span>
              ) : null}
              <div className="flex min-h-6 items-center justify-between gap-3 pl-6">
                {current ? (
                  <span className="text-sm text-muted">{t("sites.current")}</span>
                ) : (
                  <Link
                    to={`/admin/sites/${entry.site}/leaves/${doc.leaf}`}
                    className="text-sm leading-6 font-medium"
                  >
                    {t("sites.openVersion", { site: name })}
                  </Link>
                )}
                {holds(access, entry.site, "publish") ? (
                  <SwitchControl
                    id={id}
                    aria-label={t("sites.enabledOn", { site: name })}
                    checked={enabled}
                    onCheckedChange={(next) => {
                      if (!next) setDisabling({ site: entry.site, open: true });
                      else if (entry.state === "disabled") void enableKept(options, entry.site);
                      else setEnabling(entry.site);
                    }}
                  />
                ) : null}
              </div>
            </li>
          );
        })}
      </ul>
      <DisableDialog
        open={disabling.open}
        site={disabling.site}
        options={options}
        switchId={switchIdOf(disabling.site)}
        saveFirst={dirty && disabling.site === site}
        onClose={() => {
          setDisabling((current) => ({ ...current, open: false }));
        }}
      />
      {enabling === null ? null : (
        <EnableDialog
          open
          site={enabling}
          sources={sourceSites(doc, access, enabling)}
          options={options}
          finalFocus={() => document.getElementById(switchIdOf(enabling))}
          onClose={() => {
            setEnabling(null);
          }}
        />
      )}
    </DetailsSection>
  );
}

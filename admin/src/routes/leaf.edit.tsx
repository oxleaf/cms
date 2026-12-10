import { useEffect, useState } from "react";
import { ChevronDown } from "lucide-react";
import { useAdminRouter } from "../app/adminRouter";
import { useCurrentSite } from "../app/currentSite";
import { DeleteLeafDialog } from "../app/DeleteLeafDialog";
import { panelUrl } from "../app/panelQuery";
import { ScreenHeading } from "../app/ScreenHeading";
import type { ViewProps } from "../app/views";
import { useData } from "../data/context";
import { siteOf, useSchema, type SchemaDescription } from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { backups } from "../form/backup";
import { useUnsavedGuard } from "../form/guard";
import { LeafFormView } from "../form/LeafFormView";
import { createLeafForm, useFormState, useLeafForm, type LeafForm } from "../form/model";
import { SlugField } from "../form/SlugField";
import type { RefSeed } from "../form/refs";
import type { Fields } from "../form/types";
import { t } from "../i18n";
import { formatDateTime, formatTime } from "../i18n/format";
import { Banner } from "../ui/Banner";
import { Button } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import { Menu } from "../ui/Menu";
import { StatusBadge, type Status } from "../ui/StatusBadge";
import { useToasts } from "../ui/Toast";

/** The part of `leaf_get` the screen reads. */
interface LeafDoc {
  leaf: string;
  title: string;
  status: Status;
  content_type: string;
  slug: string | null;
  path: string | null;
  url: string | null;
  version: number;
  fields: Fields;
  live: { published_at: string } | null;
  publish_at: string | null;
  localizations: readonly { site: string; state: "absent" | "enabled" | "disabled" }[];
}

/** The `refs` prop: the summaries of the references in the working draft. */
function refsOf(value: unknown): RefSeed {
  return typeof value === "object" && value !== null ? value : {};
}

/** The save state text: empty on a clean load. */
function SaveStateText({ form }: { form: LeafForm }) {
  const save = useFormState(form, (state) => state.save);
  let text = "";
  if (save.phase === "dirty") text = t("leaf.state.unsaved");
  else if (save.phase === "saving") text = t("leaf.state.saving");
  else if (save.phase === "saved") text = t("leaf.state.saved", { time: formatTime(save.at) });
  else if (save.phase === "failed") text = t("leaf.state.failed");
  return (
    <span role="status" className="text-base text-muted">
      {text}
    </span>
  );
}

/** "You have unsaved changes from {time} on this device." with "Restore" and "Discard". */
function BackupBanner({ form }: { form: LeafForm }) {
  const offer = useFormState(form, (state) => state.offer);
  if (offer === null) return null;
  return (
    <Banner>
      <span className="flex-1">{t("backup.banner", { time: formatTime(offer.saved_at) })}</span>
      <Button
        onClick={() => {
          form.restoreBackup();
        }}
      >
        {t("backup.restore")}
      </Button>
      <Button
        variant="ghost"
        onClick={() => {
          form.discardBackup();
        }}
      >
        {t("backup.discard")}
      </Button>
    </Banner>
  );
}

/** The guard of a dirty form, rendered beside it. */
function Guard({ form, title }: { form: LeafForm; title: string }) {
  const dirty = useFormState(form, (state) => state.dirty);
  return useUnsavedGuard(dirty, title, () => {
    form.discardChanges();
  });
}

/** The leaf's form with its frame: action bar, aside, banners. Mounted once per leaf and site. */
function Editor({
  doc,
  site,
  schema,
  props,
}: {
  doc: LeafDoc;
  site: string;
  schema: SchemaDescription;
  props: Record<string, unknown>;
}) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const data = useData();
  const session = useSession();
  const sessionStore = useSessionStore();
  const toasts = useToasts();
  const place = siteOf(schema, site);
  const access = (props["access"] ?? {}) as Readonly<Record<string, readonly string[] | undefined>>;
  const actions = access[site] ?? [];
  const mayEdit = actions.includes("edit");
  const readOnly = !mayEdit && !actions.includes("translate");
  const mayPublish = actions.includes("publish");
  const mayDelete = actions.includes("delete");
  const [backupStore] = useState(() => (readOnly ? null : backups()));
  const [deleting, setDeleting] = useState(false);
  const breadcrumb = (props["breadcrumb"] ?? {}) as { panel?: string | null };

  const [values] = useState(() => ({ slug: doc.slug ?? "", fields: doc.fields }));
  const form = useLeafForm(values, (api) =>
    createLeafForm({
      schema,
      contentType: doc.content_type,
      values,
      baseVersion: doc.version,
      site,
      leaf: doc.leaf,
      data,
      refs: refsOf(props["refs"]),
      toasts,
      texts: {
        saved: () => t("toast.saved"),
        noChanges: () => t("toast.noChanges"),
        saveFailed: () => t("toast.saveFailed"),
        denied: () => t("error.actionDenied"),
      },
      onStale: () => {
        toasts.error(t("error.kind.staleVersion"));
      },
      onTrashed: () => {
        toasts.error(t("error.kind.trashed"));
      },
      refreshSession: () => (sessionStore === null ? undefined : sessionStore.refresh(data)),
      user: session?.user.id ?? null,
      backup: backupStore,
      api,
    }),
  );

  // Mod+S saves, wherever focus is on the screen.
  useEffect(() => {
    if (readOnly) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.getModifierState("AltGraph")) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void form.saveNow();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [form, readOnly]);

  const [tab, setTab] = useState<string | null>(screen.query["tab"] ?? null);
  const onTabChange = (next: string) => {
    setTab(next);
    // The tab is part of the URL for deep links; changing it loads nothing.
    const url = new URL(window.location.href);
    url.searchParams.set("tab", next);
    window.history.replaceState(window.history.state, "", url);
  };

  const title = doc.title === "" ? t("common.untitled") : doc.title;
  const siteName = place?.site.name ?? site;
  const revisionCount = typeof props["revision_count"] === "number" ? props["revision_count"] : 0;
  const routable =
    schema.schema.content_types?.find((type) => type.handle === doc.content_type)?.routable ?? true;
  const parentPath =
    doc.path === null || doc.slug === null
      ? null
      : doc.path.slice(0, Math.max(0, doc.path.length - doc.slug.length - 1)) || "/";

  let statusText: string;
  if ((doc.status === "published" || doc.status === "changed") && doc.live !== null) {
    statusText = t("leaf.liveSince", { date: formatDateTime(doc.live.published_at) });
  } else if (doc.status === "scheduled" && doc.publish_at !== null) {
    statusText = t("leaf.publishes", { date: formatDateTime(doc.publish_at) });
  } else {
    statusText = t("leaf.notPublished", { site: siteName });
  }

  return (
    <section data-view="leaf.edit" data-loaded="yes" className="flex flex-col gap-4">
      <div className="sticky top-0 z-10 flex flex-wrap items-center gap-3 border-b border-border-default bg-bg pb-3">
        <ScreenHeading title={title} />
        <StatusBadge status={doc.status} />
        <span className="text-base text-muted">{siteName}</span>
        <span className="flex-1" />
        <SaveStateText form={form} />
        {readOnly ? null : (
          <Button
            variant="primary"
            onClick={() => {
              void form.saveNow();
            }}
          >
            {t("leaf.save")}
          </Button>
        )}
        <Menu
          label={t("leaf.more")}
          trigger={
            <>
              {t("leaf.more")}
              <Icon icon={ChevronDown} name="chevron-down" />
            </>
          }
          items={[
            {
              label: t("leaf.history"),
              onSelect: () => {
                void router.navigate(`/admin/sites/${site}/leaves/${doc.leaf}/revisions`);
              },
            },
            ...(mayDelete
              ? [
                  {
                    label: t("leaf.delete"),
                    onSelect: () => {
                      setDeleting(true);
                    },
                  },
                ]
              : []),
          ]}
        />
      </div>
      {readOnly ? <Banner>{t("leaf.readOnly", { site: siteName })}</Banner> : null}
      <BackupBanner form={form} />
      <div className="flex flex-col gap-6 lg:flex-row">
        <div className="flex max-w-3xl min-w-0 flex-1 flex-col">
          <LeafFormView
            form={form}
            tab={tab}
            onTabChange={onTabChange}
            title={title}
            readOnly={readOnly}
            editShared={mayEdit}
            groupName={place?.group.name ?? ""}
            leaf={doc.leaf}
          />
        </div>
        <aside aria-label={t("leaf.details")} className="flex w-full flex-col gap-4 lg:w-80">
          <div className="flex flex-col gap-2 rounded-lg border border-border-default bg-surface p-4">
            <p className="text-base text-text">{statusText}</p>
            {mayPublish || readOnly ? null : (
              <p className="text-sm text-muted">{t("leaf.noPublishRights")}</p>
            )}
          </div>
          {routable ? (
            <div className="flex flex-col gap-2 rounded-lg border border-border-default bg-surface p-4">
              <SlugField form={form} parentPath={parentPath} disabled={readOnly} />
              {doc.url !== null && (doc.status === "published" || doc.status === "changed") ? (
                <a
                  href={doc.url}
                  target="_blank"
                  rel="noreferrer"
                  className="text-base text-accent underline"
                >
                  {t("leaf.viewLive")}
                </a>
              ) : null}
            </div>
          ) : null}
          <Link to={`/admin/sites/${site}/leaves/${doc.leaf}/revisions`}>
            {t("leaf.historyCount", { n: revisionCount })}
          </Link>
        </aside>
      </div>
      <Guard form={form} title={title} />
      {mayDelete ? (
        <DeleteLeafDialog
          open={deleting}
          onClose={() => {
            setDeleting(false);
          }}
          leaf={doc.leaf}
          title={title}
          groupName={place?.group.name ?? ""}
          onDeleted={() => {
            router.setGuard(null);
            void router.navigate(
              breadcrumb.panel === null || breadcrumb.panel === undefined
                ? `/admin/sites/${site}`
                : panelUrl(site, breadcrumb.panel),
            );
          }}
        />
      ) : null}
    </section>
  );
}

/**
 * The view `leaf.edit`: the one leaf form of the edit screen, under its action bar with the
 * title, the status and the site. On a site where the leaf is not enabled it shows that instead.
 */
export default function View({ props }: ViewProps) {
  const schema = useSchema();
  const place = useCurrentSite();
  const router = useAdminRouter();
  const screen = router.useScreen();
  const site = screen.params["site"] ?? place?.site.handle ?? "";
  const doc = props["leaf"] as LeafDoc | undefined;
  if (doc === undefined || schema === null) {
    return <section data-view="leaf.edit" data-loaded="no" />;
  }
  const siteName = place?.site.name ?? "";
  if (doc.status === "disabled") {
    const elsewhere = doc.localizations.find(
      (entry) => entry.state === "enabled" && entry.site !== site,
    );
    const elsewhereName =
      elsewhere === undefined ? null : (siteOf(schema, elsewhere.site)?.site.name ?? null);
    const title = doc.title === "" ? t("common.untitled") : doc.title;
    return (
      <section data-view="leaf.edit" data-loaded="yes" className="flex flex-col gap-4">
        <div className="flex flex-wrap items-center gap-3 border-b border-border-default pb-3">
          <ScreenHeading title={title} />
          <StatusBadge status={doc.status} />
          <span className="text-base text-muted">{siteName}</span>
        </div>
        <div className="flex flex-col items-start gap-2">
          <p className="text-base text-text">{t("sites.notEnabled", { site: siteName })}</p>
          {elsewhere === undefined || elsewhereName === null ? null : (
            <Link to={`/admin/sites/${elsewhere.site}/leaves/${doc.leaf}`}>
              {t("sites.openVersion", { site: elsewhereName })}
            </Link>
          )}
        </div>
      </section>
    );
  }
  return <Editor key={`${doc.leaf}@${site}`} doc={doc} site={site} schema={schema} props={props} />;
}

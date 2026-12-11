import { useEffect, useState } from "react";
import { siteAccess } from "../app/access";
import { useAdminRouter } from "../app/adminRouter";
import { useCurrentSite } from "../app/currentSite";
import { previousScreen } from "../app/history";
import { panelUrl } from "../app/panelQuery";
import { ScreenHeading } from "../app/ScreenHeading";
import type { ViewProps } from "../app/views";
import { useData } from "../data/context";
import {
  contentTypeOf,
  useSchema,
  type ContentTypeDescription,
  type SchemaDescription,
} from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { useVersionWatcher } from "../data/version";
import { controlId } from "../form/Field";
import { useUnsavedGuard } from "../form/guard";
import { LeafFormView } from "../form/LeafFormView";
import { createLeafForm, useFormState, useLeafForm, type LeafForm } from "../form/model";
import { SlugField } from "../form/SlugField";
import { blankFields } from "../form/blank";
import { pickLabel, t, useLanguage } from "../i18n";
import { isShortcut, modalOpen } from "../lib/shortcuts";
import { Button } from "../ui/Button";
import { useToasts } from "../ui/Toast";

interface ParentSummary {
  leaf: string;
  title: string;
  path: string | null;
}

function Guard({ form, title }: { form: LeafForm; title: string }) {
  const dirty = useFormState(form, (state) => state.dirty);
  return useUnsavedGuard(dirty, title);
}

function Creator({
  schema,
  type,
  site,
  parent,
  props,
}: {
  schema: SchemaDescription;
  type: ContentTypeDescription;
  site: string;
  parent: ParentSummary | null;
  props: Record<string, unknown>;
}) {
  const router = useAdminRouter();
  const data = useData();
  const session = useSession();
  const sessionStore = useSessionStore();
  const language = useLanguage();
  const place = useCurrentSite();
  const toasts = useToasts();
  const watcher = useVersionWatcher();
  const typeLabel = pickLabel(type.label, language);
  const breadcrumb = (props["breadcrumb"] ?? {}) as { panel?: string | null };
  const mayPublish = siteAccess(session, site)?.leaf_actions.includes("publish") ?? false;

  const [values] = useState(() => ({ slug: "", fields: blankFields(type) }));
  const form = useLeafForm(values, (api) =>
    createLeafForm({
      schema,
      contentType: type.handle,
      values,
      baseVersion: null,
      site,
      parent: parent?.leaf ?? null,
      data,
      toasts,
      followSlug: true,
      texts: {
        saveFailed: () => t("toast.saveFailed"),
        denied: () => t("error.actionDenied"),
        created: () => t("toast.created", { type: typeLabel }),
        published: () => t("toast.published", { site: place?.site.name ?? site }),
      },
      navigate: async (to, opts) => {
        router.setGuard(null);
        await router.navigate(to, opts);
      },
      refreshSession: () => (sessionStore === null ? undefined : sessionStore.refresh(data)),
      schemaStale: () => watcher?.isStale() === true,
      api,
    }),
  );
  const title = useTitle(form, type.title);

  // The title takes focus once the screen is shown.
  useEffect(() => {
    document.getElementById(controlId([{ field: type.title }]))?.focus();
  }, [type.title]);

  // Mod+S saves, wherever focus is on the screen; a dialog over the screen keeps the key from it.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isShortcut(event, "s")) return;
      event.preventDefault();
      if (!modalOpen()) void form.saveNow();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [form]);

  // Busy from the create until the created leaf is open, through the publish of "Save and publish".
  const busy = useFormState(
    form,
    (state) => state.save.phase === "saving" || state.created !== null,
  );
  const cancelTarget =
    previousScreen() ??
    (breadcrumb.panel === null || breadcrumb.panel === undefined
      ? `/admin/sites/${site}`
      : panelUrl(site, breadcrumb.panel));
  const heading = t("leaf.create.title", { type: typeLabel });

  return (
    <section className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-3 border-b border-border-default pb-3">
        <ScreenHeading title={heading} />
        <span className="flex-1" />
        <Button
          onClick={() => {
            void router.navigate(cancelTarget);
          }}
        >
          {t("common.cancel")}
        </Button>
        <Button aria-disabled aria-describedby="create-preview-reason">
          {t("leaf.preview")}
        </Button>
        <span id="create-preview-reason" className="sr-only">
          {t("leaf.create.previewReason")}
        </span>
        <Button
          variant={mayPublish ? "secondary" : "primary"}
          busy={busy}
          onClick={() => {
            void form.saveNow();
          }}
        >
          {t("leaf.save")}
        </Button>
        {mayPublish ? (
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              void form.publish();
            }}
          >
            {t("leaf.saveAndPublish")}
          </Button>
        ) : null}
      </div>
      <div className="flex flex-col gap-6 lg:flex-row">
        <div className="flex max-w-3xl min-w-0 flex-1 flex-col">
          <LeafFormView
            form={form}
            title={title === "" ? t("common.untitled") : title}
            readOnly={false}
            editShared
            groupName={place?.group.name ?? ""}
            leaf={null}
          />
        </div>
        <aside aria-label={t("leaf.details")} className="flex w-full flex-col gap-4 lg:w-80">
          <div className="rounded-lg border border-border-default bg-surface p-4">
            <p className="text-base text-muted">{t("leaf.notSaved")}</p>
          </div>
          {type.routable ? (
            <div className="flex flex-col gap-2 rounded-lg border border-border-default bg-surface p-4">
              <SlugField form={form} parentPath={parent?.path ?? ""} disabled={false} />
            </div>
          ) : null}
        </aside>
      </div>
      <Guard form={form} title={title === "" ? t("common.untitled") : title} />
    </section>
  );
}

/** The title the user typed, for the guard's text. */
function useTitle(form: LeafForm, titleHandle: string): string {
  const value = useFormState(form, () => form.values.fields[titleHandle]);
  return typeof value === "string" ? value : "";
}

/**
 * The view `leaf.create`: a new leaf of a content type under a parent, on the current site. The
 * slug follows the title until it is edited by hand. "Save" creates the leaf as a draft on this
 * site only and opens it.
 */
export default function View({ props }: ViewProps) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const site = screen.params["site"] ?? "";
  const contentType = typeof props["content_type"] === "string" ? props["content_type"] : "";
  const parent = (props["parent"] ?? null) as ParentSummary | null;
  const type = schema === null ? null : contentTypeOf(schema, contentType);
  if (schema === null || type === null) return <section />;
  return (
    <Creator
      key={`${site}/${contentType}/${parent?.leaf ?? ""}`}
      schema={schema}
      type={type}
      site={site}
      parent={parent}
      props={props}
    />
  );
}

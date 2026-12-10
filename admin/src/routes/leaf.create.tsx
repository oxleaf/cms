import { useContext, useEffect, useRef, useState } from "react";
import { siteAccess } from "../app/access";
import { runAction } from "../app/actions";
import { useAdminRouter } from "../app/adminRouter";
import { useCurrentSite } from "../app/currentSite";
import { previousScreen } from "../app/history";
import { panelUrl } from "../app/panelQuery";
import { ScreenHeading } from "../app/ScreenHeading";
import type { ViewProps } from "../app/views";
import { DataContext } from "../data/context";
import { AdminError, fieldProblems } from "../data/errors";
import { contentTypeOf, fieldOf, useSchema } from "../data/schema";
import { useSession } from "../data/session";
import { useUnsavedGuard } from "../form/guard";
import { slugify } from "../form/slug";
import { pickLabel, t, tMessage, useLanguage } from "../i18n";
import { Button } from "../ui/Button";
import { TextInput } from "../ui/TextInput";
import { useToasts } from "../ui/Toast";

/** The slug's field path in a server problem. */
const SLUG_PATH = "@slug";

interface ParentSummary {
  leaf: string;
  title: string;
  path: string | null;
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
  const session = useSession();
  const language = useLanguage();
  const place = useCurrentSite();
  const data = useContext(DataContext);
  const toasts = useToasts();
  const site = screen.params["site"] ?? "";
  const contentType = typeof props["content_type"] === "string" ? props["content_type"] : "";
  const parent = (props["parent"] ?? null) as ParentSummary | null;
  const breadcrumb = (props["breadcrumb"] ?? {}) as { panel?: string | null };
  const type = schema === null ? null : contentTypeOf(schema, contentType);
  const typeLabel = type === null ? "" : pickLabel(type.label, language);
  const titleField = fieldOf(type, type?.title ?? "title");
  const titleLabel =
    titleField === null ? t("leaf.create.titleField") : pickLabel(titleField.label, language);
  const routable = type?.routable ?? true;

  const [title, setTitle] = useState("");
  const [slug, setSlug] = useState("");
  const [slugEdited, setSlugEdited] = useState(false);
  const [errors, setErrors] = useState<{
    title: string | null;
    slug: string | null;
    other: readonly string[];
  }>({
    title: null,
    slug: null,
    other: [],
  });
  const [busy, setBusy] = useState(false);
  const titleRef = useRef<HTMLInputElement>(null);

  const dirty = title !== "" || slug !== "";
  const guardDialog = useUnsavedGuard(dirty, title === "" ? t("common.untitled") : title);
  const mayPublish = siteAccess(session, site)?.leaf_actions.includes("publish") ?? false;

  useEffect(() => {
    titleRef.current?.focus();
  }, []);

  const save = async (publish: boolean) => {
    if (busy || data === null) return;
    setBusy(true);
    const fields: Record<string, unknown> = { [type?.title ?? "title"]: title };
    let created: { leaf: string; version: number } | null = null;
    try {
      created = await data.dispatch("leaf_create", {
        site,
        parent: parent?.leaf ?? null,
        content_type: contentType,
        fields,
        ...(routable && slug !== "" ? { slug } : {}),
      });
    } catch (error) {
      setBusy(false);
      if (error instanceof AdminError && error.kind === "validation_failed") {
        const next = {
          title: null as string | null,
          slug: null as string | null,
          other: [] as string[],
        };
        for (const problem of fieldProblems(error)) {
          const text = tMessage(problem.key, problem.args);
          if (problem.path === SLUG_PATH) next.slug = text;
          else if (problem.path === (type?.title ?? "title")) next.title = text;
          else next.other.push(text);
        }
        setErrors(next);
        return;
      }
      await runAction({
        data,
        toasts,
        perform: () => Promise.reject(error instanceof Error ? error : new Error(String(error))),
      });
      return;
    }
    const made = created;
    router.setGuard(null);
    toasts.success(t("toast.created", { type: typeLabel }));
    if (publish) {
      const result = await runAction({
        data,
        toasts,
        perform: () =>
          data.dispatch("leaf_publish", {
            leaf: made.leaf,
            site,
            base_version: made.version,
          }),
      });
      if (result !== undefined)
        toasts.success(t("toast.published", { site: place?.site.name ?? site }));
    }
    setBusy(false);
    await router.navigate(`/admin/sites/${site}/leaves/${made.leaf}`, { replace: true });
  };

  // Mod+S saves, wherever focus is on the screen.
  const saveRef = useRef(save);
  saveRef.current = save;
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.getModifierState("AltGraph")) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void saveRef.current(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const cancelTarget =
    previousScreen() ??
    (breadcrumb.panel === null || breadcrumb.panel === undefined
      ? `/admin/sites/${site}`
      : panelUrl(site, breadcrumb.panel));
  const parentPath = parent?.path ?? "";
  const path = `${parentPath === "/" ? "" : parentPath}/${slug}`;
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
        <Button disabled aria-describedby="create-preview-reason">
          {t("leaf.preview")}
        </Button>
        <span id="create-preview-reason" className="sr-only">
          {t("leaf.create.previewReason")}
        </span>
        <Button
          variant={mayPublish ? "secondary" : "primary"}
          busy={busy}
          onClick={() => {
            void save(false);
          }}
        >
          {t("leaf.save")}
        </Button>
        {mayPublish ? (
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              void save(true);
            }}
          >
            {t("leaf.saveAndPublish")}
          </Button>
        ) : null}
      </div>
      {errors.other.length > 0 ? (
        <ul
          role="alert"
          className="flex flex-col gap-1 rounded-md border border-danger p-3 text-base text-danger"
        >
          {errors.other.map((text) => (
            <li key={text}>{text}</li>
          ))}
        </ul>
      ) : null}
      <div className="flex flex-col gap-6 lg:flex-row">
        <form
          className="flex max-w-3xl flex-1 flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            void save(false);
          }}
        >
          <TextInput
            ref={titleRef}
            label={titleLabel}
            value={title}
            error={errors.title}
            onChange={(event) => {
              const value = event.target.value;
              setTitle(value);
              if (!slugEdited) setSlug(slugify(value));
              if (errors.title !== null) setErrors({ ...errors, title: null });
            }}
          />
        </form>
        <aside aria-label={t("leaf.details")} className="flex w-full flex-col gap-4 lg:w-80">
          <div className="rounded-lg border border-border-default bg-surface p-4">
            <p className="text-base text-muted">{t("leaf.notSaved")}</p>
          </div>
          {routable ? (
            <div className="flex flex-col gap-2 rounded-lg border border-border-default bg-surface p-4">
              <TextInput
                label={t("leaf.slug")}
                value={slug}
                error={errors.slug}
                onChange={(event) => {
                  setSlug(event.target.value);
                  setSlugEdited(true);
                  if (errors.slug !== null) setErrors({ ...errors, slug: null });
                }}
              />
              <p className="text-sm text-muted">{path}</p>
            </div>
          ) : null}
        </aside>
      </div>
      {guardDialog}
    </section>
  );
}

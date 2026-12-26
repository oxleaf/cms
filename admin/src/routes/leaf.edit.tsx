import { ActionBar, EditorBar, UNDER_BAR } from "../app/ActionBar";
import { clsx } from "clsx";
import {
  lazy,
  Suspense,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import {
  Activity,
  Check,
  Copy,
  Ellipsis,
  Eye,
  FolderInput,
  Globe,
  History as HistoryIcon,
  PanelRight,
  Trash2,
} from "lucide-react";
import { hasCapability } from "../app/access";
import { useAdminRouter } from "../app/adminRouter";
import { useCurrentSite } from "../app/currentSite";
import { CopyFromSiteDialog } from "../app/CopyFromSiteDialog";
import { DeleteLeafDialog } from "../app/DeleteLeafDialog";
import { DetailsPanel } from "../app/DetailsPanel";
import { DetailsSection } from "../app/DetailsSection";
import { failureHandler } from "../app/failure";
import { HistorySection } from "../app/HistorySection";
import { accessOf, holds, type LeafDoc } from "../app/leafDoc";
import {
  PublishControls,
  ScheduleDialog,
  StatusSection,
  UnpublishDialog,
  type ScheduleProblems,
  type ScheduleTimes,
} from "../app/LeafWorkflow";
import { MoveDialog, type TreeLeaf } from "../app/MoveDialog";
import { OwnedChildren, type OwnedChildrenData } from "../app/OwnedChildren";
import { panelUrl } from "../app/panelQuery";
import type { RevisionRow } from "../app/revisionEvent";
import { ScreenHeading } from "../app/ScreenHeading";
import { EnableDialog, enableKept, SitesSection, sourceSites } from "../app/SitesSection";
import type { ViewProps } from "../app/views";
import { useData } from "../data/context";
import { DescriptionContext } from "../data/resources";
import { AdminError, fieldProblems } from "../data/errors";
import { contentTypeOf, panelOf, siteOf, useSchema, type SchemaDescription } from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { useVersionWatcher } from "../data/version";
import { backups } from "../form/backup";
import { createFollowContext, followStateOf } from "../form/follow";
import { messageArgs } from "../form/messages";
import { parseFieldPath } from "../form/paths";
import { pathLabels } from "../form/validation/labels";
import { useUnsavedGuard } from "../form/guard";
import { LeafFormView } from "../form/LeafFormView";
import { createLeafForm, useFormState, useLeafForm, type LeafForm } from "../form/model";
import { SlugField } from "../form/SlugField";
import type { RefSeed } from "../form/refs";
import { pickLabel, t, tMessage, useLanguage } from "../i18n";
import { formatTime } from "../i18n/format";
import { DOCK, RAIL, useMediaQuery, WIDE } from "../lib/media";
import { isShortcut, modalOpen } from "../lib/shortcuts";
import { createPreviewController } from "../preview/controller";
import {
  deviceOf,
  previewAvailability,
  readPaneState,
  writePaneState,
  type PreviewDevice,
} from "../preview/pane";
import { PreviewPane, PreviewSplitter } from "../preview/PreviewPane";
import { pollInterval } from "../state/config";
import { conflictHandlers, createLeafConflict } from "../state/conflict";
import { AlsoHere, ConflictBanner, LeafConflictDialogs } from "../state/ConflictDialogs";
import { createLeafPresence } from "../state/presence";
import { AlertDialog } from "../ui/AlertDialog";
import { Banner } from "../ui/Banner";
import { Button, buttonClass } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { DocumentLink, Link } from "../ui/Link";
import { Menu, type MenuItem } from "../ui/Menu";
import { StatusBadge } from "../ui/StatusBadge";
import { useToasts } from "../ui/Toast";

/** The `refs` prop: the summaries of the references in the working draft. */
/** The leaf slots of extensions: loaded only when a leaf has one. */
const LeafSlot = lazy(() => import("../resource/slots"));
const PublishOnSitesDialog = lazy(() => import("../app/PublishOnSitesDialog"));

function refsOf(value: unknown): RefSeed {
  return typeof value === "object" && value !== null ? value : {};
}

/** The controls that open the preview and Details, for the focus when these close. */
const PREVIEW_ID = "leaf-preview";
const DETAILS_ID = "leaf-details";
const MORE_ID = "leaf-more";

/** The save state text: empty on a clean load. */
function SaveStateText({ form }: { form: LeafForm }) {
  const save = useFormState(form, (state) => state.save);
  let text = "";
  if (save.phase === "dirty") text = t("leaf.state.unsaved");
  else if (save.phase === "saving") text = t("leaf.state.saving");
  else if (save.phase === "saved") text = t("leaf.state.saved", { time: formatTime(save.at) });
  else if (save.phase === "failed") text = t("leaf.state.failed");
  // On the smallest phones it has a line of its own, there before the text is, so that the form
  // does not move under the first key.
  return (
    <span
      role="status"
      className="inline-flex items-center gap-1.5 text-sm text-muted max-xs:min-h-4.5 max-xs:w-full xs:ml-auto"
    >
      {save.phase === "saved" ? <Icon icon={Check} name="check" /> : null}
      {save.phase === "dirty" || save.phase === "failed" ? (
        <span
          aria-hidden="true"
          className={clsx(
            "size-1.5 shrink-0 rounded-full",
            save.phase === "failed" ? "bg-danger" : "bg-warning",
          )}
        />
      ) : null}
      {text}
    </span>
  );
}

/**
 * "You have unsaved changes from {time} on this device." with "Restore" and "Discard". When the form
 * has changes made since it opened, "Restore" first asks "Replace your recent changes?" (UX 6.1);
 * "Cancel" keeps the form, the banner and the form's own backup of those changes as they are.
 */
function BackupBanner({ form }: { form: LeafForm }) {
  const offer = useFormState(form, (state) => state.offer);
  const [asking, setAsking] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);
  if (offer === null) return null;
  const time = formatTime(offer.saved_at);
  return (
    <>
      <Banner>
        <span className="flex-1">{t("backup.banner", { time })}</span>
        <Button
          onClick={() => {
            if (form.getState().dirty) setAsking(true);
            else form.restoreBackup();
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
      <AlertDialog
        open={asking}
        onOpenChange={(open) => {
          if (!open) setAsking(false);
        }}
        title={t("backup.replace.title")}
        description={t("backup.replace.text", { time })}
        initialFocus={cancelRef}
      >
        <Button
          ref={cancelRef}
          onClick={() => {
            setAsking(false);
          }}
        >
          {t("common.cancel")}
        </Button>
        <Button
          variant="danger"
          onClick={() => {
            setAsking(false);
            form.restoreBackup();
          }}
        >
          {t("backup.restore")}
        </Button>
      </AlertDialog>
    </>
  );
}

/** The guard of a dirty form, rendered beside it. */
function Guard({ form, title }: { form: LeafForm; title: string }) {
  const dirty = useFormState(form, (state) => state.dirty);
  return useUnsavedGuard(dirty, title, () => {
    form.discardChanges();
  });
}

/**
 * "Move…" of the edit screen: the move dialog of the leaf's tree panel (UX 5.4), offering the
 * panel's root and its children before anything is typed.
 */
function MoveLeafDialog({
  doc,
  site,
  panel,
  onClose,
}: {
  doc: LeafDoc;
  site: string;
  panel: string;
  onClose: () => void;
}) {
  const data = useData();
  const [candidates, setCandidates] = useState<readonly TreeLeaf[]>([]);
  useEffect(() => {
    let alive = true;
    const load = async () => {
      const top = await data.read("tree_list", { site, panel });
      const root = top.items[0];
      const children =
        root === undefined
          ? []
          : (await data.read("tree_list", { site, panel, parent: root.leaf })).items;
      if (alive) setCandidates([...top.items, ...children]);
    };
    // Without them the options come from the search.
    load().catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [data, site, panel]);
  return (
    <MoveDialog
      open
      onClose={onClose}
      leaf={{
        leaf: doc.leaf,
        title: doc.title,
        content_type: doc.content_type,
        path: doc.path,
        parent: doc.parent,
      }}
      site={site}
      panel={panel}
      candidates={candidates}
      onMoved={() => undefined}
    />
  );
}

/**
 * The leaf's form with its frame: action bar, aside, banners. The shell mounts the view once per
 * leaf and site.
 */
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
  const language = useLanguage();
  const watcher = useVersionWatcher();
  const place = siteOf(schema, site);
  const siteName = place?.site.name ?? site;
  const access = accessOf(props);
  const mayEdit = holds(access, site, "edit");
  const mayTranslate = holds(access, site, "translate");
  const readOnly = !mayEdit && !mayTranslate;
  const mayPublish = holds(access, site, "publish");
  const mayDelete = holds(access, site, "delete");
  const mayMove = holds(access, site, "move");
  const [backupStore] = useState(() => (readOnly ? null : backups()));
  const [deleting, setDeleting] = useState(false);
  const [copying, setCopying] = useState(false);
  const [moving, setMoving] = useState(false);
  const [workflowDialog, setWorkflowDialog] = useState<"schedule" | "unpublish" | null>(null);
  const [scheduleFocus, setScheduleFocus] = useState<"menu" | "card">("menu");
  const breadcrumb = (props["breadcrumb"] ?? {}) as { panel?: string | null };
  const contentType = contentTypeOf(schema, doc.content_type);
  const owned = props["owned_children"] as OwnedChildrenData | undefined;
  const [conflict] = useState(() =>
    createLeafConflict({
      data,
      order: contentType?.fields.map((field) => field.handle) ?? [],
      toasts,
      onLoaded: () => {
        void router.reload();
      },
    }),
  );
  const onFailure = failureHandler(toasts, conflict, data, sessionStore, () => router.reload());

  const [values] = useState(() => ({ slug: doc.slug ?? "", fields: doc.fields ?? {} }));
  const form = useLeafForm(values, (api) => {
    const created = createLeafForm({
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
        published: (output) => {
          const redirects =
            typeof output["redirects_created"] === "number" ? output["redirects_created"] : 0;
          return redirects > 0
            ? t("toast.publishedRedirects", { site: siteName, n: redirects })
            : t("toast.published", { site: siteName });
        },
        savedSkipped: (skipped) => {
          const names = skipped.map((entry) => siteOf(schema, entry.site)?.site.name ?? entry.site);
          const first = skipped[0]?.problems[0];
          if (skipped.length === 1 && first !== undefined) {
            const labels = pathLabels(
              parseFieldPath(first.path),
              schema,
              doc.content_type,
              language,
              api.state.values.fields,
            );
            const message = tMessage(first.key, messageArgs(first.key, first.args ?? {}, schema));
            return t("toast.savedSkipped", {
              site: names[0] ?? "",
              problem: labels.length === 0 ? message : `${labels.join(" › ")}: ${message}`,
            });
          }
          return t("toast.savedSkippedMany", { n: skipped.length, sites: names.join(", ") });
        },
      },
      ...conflictHandlers(conflict),
      refreshSession: () => (sessionStore === null ? undefined : sessionStore.refresh(data)),
      user: session?.user.id ?? null,
      backup: backupStore,
      schemaStale: () => watcher?.isStale() === true,
      api,
    });
    conflict.attach(created);
    return created;
  });

  // Presence: who else has the leaf open, and whether its draft changed or went to the trash.
  const [presence] = useState(() =>
    createLeafPresence({ form, conflict, data, intervalMs: pollInterval() }),
  );
  useEffect(() => {
    presence.start();
    return () => {
      presence.stop();
    };
  }, [presence]);

  // The live preview of this leaf on this site.
  const [preview] = useState(() =>
    createPreviewController({ data, form, conflict, mayEdit: !readOnly }),
  );
  const previewAlive = useRef(false);
  useEffect(() => {
    previewAlive.current = true;
    return () => {
      previewAlive.current = false;
      // A remount in the same commit (React's strict mode) keeps the controller.
      queueMicrotask(() => {
        if (!previewAlive.current) preview.destroy();
      });
    };
  }, [preview]);

  // Props read again (after a save or another write) that show another version than the form's:
  // someone wrote in between. A reload during a save is checked once the save settled, and may
  // then be older than what was saved.
  const savePhase = useFormState(form, (state) => state.save.phase);
  const checkedVersion = useRef(doc.version);
  useEffect(() => {
    if (savePhase === "saving" || doc.version === checkedVersion.current) return;
    checkedVersion.current = doc.version;
    if (doc.version !== null && doc.version > (form.baseVersion ?? 0)) {
      void conflict.newerVersion({
        actor: doc.draft?.updated_by ?? null,
        at: doc.draft?.updated_at ?? null,
      });
    }
  }, [conflict, doc.draft, doc.version, form, savePhase]);

  // Mod+S saves, wherever focus is on the screen; a dialog over the screen keeps the key from it.
  useEffect(() => {
    if (readOnly) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isShortcut(event, "s")) return;
      event.preventDefault();
      if (!modalOpen()) void form.saveNow();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [form, readOnly]);

  const [tab, setTab] = useState<string | null>(screen.query["tab"] ?? null);
  // The slots of the leaf's content type, of resources the user may see.
  const slots = useContext(DescriptionContext).slots.filter((slot) =>
    slot.content_types.includes(doc.content_type),
  );
  const slotView = (slot: (typeof slots)[number]) => (
    <Suspense key={slot.handle} fallback={null}>
      <LeafSlot slot={slot} leaf={doc.leaf} site={site} />
    </Suspense>
  );
  const onTabChange = (next: string) => {
    setTab(next);
    // The tab is part of the URL for deep links; changing it loads nothing.
    const url = new URL(window.location.href);
    url.searchParams.set("tab", next);
    window.history.replaceState(window.history.state, "", url);
  };

  // The preview pane: open when the URL asks for it or the user left it open, if there is a page.
  const user = session?.user.id ?? "";
  const availability = previewAvailability(contentType ?? { routable: true }, true, doc.path);
  const previewReasonId = useId();
  const headingId = useId();
  const previewHref = (open: boolean, device: PreviewDevice) => {
    const params = new URLSearchParams();
    if (tab !== null) params.set("tab", tab);
    if (open) {
      params.set("preview", "1");
      if (device !== "full") params.set("device", device);
    }
    const query = params.toString();
    return `/admin/sites/${site}/leaves/${doc.leaf}${query === "" ? "" : `?${query}`}`;
  };
  const wide = useMediaQuery(WIDE);
  const phone = !useMediaQuery(RAIL);
  const compact = !useMediaQuery(DOCK);
  const [pane, setPane] = useState(() => {
    const stored = readPaneState(user);
    return {
      // On a phone the preview covers the whole editor, so only its URL opens it there.
      open: availability === "ok" && (screen.query["preview"] === "1" || (stored.open && !phone)),
      width: stored.width,
      device: deviceOf(screen.query["device"]),
      formScroll: null as number | null,
    };
  });
  const [detailsOpen, setDetailsOpen] = useState(false);
  const splitRef = useRef<HTMLDivElement>(null);
  const frameRef = useRef<HTMLIFrameElement>(null);
  // The URL is corrected once on mount, so it says whether the pane is open.
  const [urlFix] = useState(() =>
    pane.open === (screen.query["preview"] === "1") ? null : previewHref(pane.open, pane.device),
  );
  useEffect(() => {
    if (urlFix !== null) void router.navigate(urlFix, { replace: true });
  }, [router, urlFix]);
  useEffect(() => {
    if (pane.open) preview.open();
    else preview.close();
  }, [preview, pane.open]);

  // From 768 to 1279 px the preview takes the form's place in the screen, which then has another
  // height: closing it scrolls back to where the form was.
  useLayoutEffect(() => {
    if (!pane.open && pane.formScroll !== null) window.scrollTo(0, pane.formScroll);
  }, [pane.open, pane.formScroll]);

  const setPreviewOpen = (open: boolean) => {
    if (open && availability !== "ok") return;
    const formScroll = window.scrollY;
    setPane((current) => ({
      ...current,
      open,
      ...(open ? { formScroll: wide ? null : formScroll } : {}),
    }));
    setDetailsOpen(false);
    if (!phone) writePaneState(user, { open, width: pane.width });
    void router.navigate(previewHref(open, pane.device), { replace: true });
  };
  const resizePreview = (width: number) => {
    setPane((current) => ({ ...current, width }));
    writePaneState(user, { open: pane.open, width });
  };
  const chooseDevice = (device: PreviewDevice) => {
    setPane((current) => ({ ...current, device }));
    void router.navigate(previewHref(true, device), { replace: true });
  };

  // Below 1280 px the preview covers the form, and Details may lie over it at any width. A refused
  // save or publish lists its problems there, so these make way in the same render, before the
  // summary takes focus. The user's own choice to keep the preview open stays stored.
  const summaryFocus = useFormState(form, (state) => state.summaryFocus);
  const [seenSummary, setSeenSummary] = useState(0);
  const [uncovered, setUncovered] = useState(0);
  if (summaryFocus !== seenSummary) {
    setSeenSummary(summaryFocus);
    if (summaryFocus > seenSummary) {
      setDetailsOpen(false);
      if (pane.open && !wide) {
        setPane({ ...pane, open: false, formScroll: null });
        setUncovered(summaryFocus);
      }
    }
  }
  const showForm = useRef(() => {});
  useEffect(() => {
    showForm.current = () => {
      void router.navigate(previewHref(false, pane.device), { replace: true });
    };
  });
  useEffect(() => {
    if (uncovered > 0) showForm.current();
  }, [uncovered]);

  // Details stands beside the form when there is room, and otherwise opens over the screen.
  const detailsColumn = wide && !pane.open;
  if (detailsColumn && detailsOpen) setDetailsOpen(false);
  const closeDetails = () => {
    setDetailsOpen(false);
  };
  // What a phone's bar leaves out is in the menu "More actions", whose button then gets the focus.
  const layerOpener = (id: string) => () =>
    document.getElementById(id) ?? document.getElementById(MORE_ID);

  // Mod+Alt+P opens and closes the preview.
  const togglePreview = useRef(() => {});
  useEffect(() => {
    togglePreview.current = () => {
      setPreviewOpen(!pane.open);
    };
  });
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isShortcut(event, "p", true) || modalOpen()) return;
      event.preventDefault();
      togglePreview.current();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const dirty = useFormState(form, (state) => state.dirty);
  const hasProblems = useFormState(form, (state) => state.problems.length > 0);
  const title = doc.title === "" ? t("common.untitled") : doc.title;
  const revisionCount = typeof props["revision_count"] === "number" ? props["revision_count"] : 0;
  const recentRevisions = Array.isArray(props["recent_revisions"])
    ? (props["recent_revisions"] as RevisionRow[])
    : [];
  const routable = contentType?.routable ?? true;
  const parentPath =
    doc.path === null || doc.slug === null
      ? null
      : doc.path.slice(0, Math.max(0, doc.path.length - doc.slug.length - 1)) || "/";
  const panel =
    breadcrumb.panel === null || breadcrumb.panel === undefined || place === null
      ? null
      : panelOf(schema, place.group.handle, breadcrumb.panel);
  const sources = sourceSites(doc, access, site);
  // "Publish on sites…": the sites of the group on which the user may publish this leaf.
  const publishSites = doc.localizations
    .filter((entry) => holds(access, entry.site, "publish"))
    .map((entry) => entry.site);
  const [publishingOnSites, setPublishingOnSites] = useState(false);
  const followState = followStateOf(doc.follows);
  const followSite = followState?.site ?? null;
  const [follow, setFollow] = useState(() =>
    followState === null
      ? null
      : createFollowContext({
          state: followState,
          siteName: siteOf(schema, followState.site)?.site.name ?? followState.site,
          leaf: doc.leaf,
          data,
          failed: () => {
            toasts.error(t("error.actionFailed"));
          },
        }),
  );
  const [followOf, setFollowOf] = useState(doc.follows);
  // A reload brings new lists: the markers show the saved state.
  if (followOf !== doc.follows) {
    setFollowOf(doc.follows);
    setFollow(
      followState === null || followSite === null
        ? null
        : createFollowContext({
            state: followState,
            siteName: siteOf(schema, followSite)?.site.name ?? followSite,
            leaf: doc.leaf,
            data,
            failed: () => {
              toasts.error(t("error.actionFailed"));
            },
          }),
    );
  }

  const publishing = useRef(false);
  const publish = () => {
    if (publishing.current) return;
    publishing.current = true;
    void form.publish().finally(() => {
      publishing.current = false;
    });
  };

  const openSchedule = (from: "menu" | "card") => {
    // "Save and schedule…" checks the whole form first, as "Save and publish" does.
    if (form.getState().problems.some((problem) => problem.origin === "client")) {
      void form.saveThen(() => Promise.resolve());
      return;
    }
    setScheduleFocus(from);
    setWorkflowDialog("schedule");
  };

  const schedule = async (times: ScheduleTimes): Promise<ScheduleProblems | null> => {
    try {
      await form.saveThen(async (baseVersion) => {
        await data.dispatch("leaf_schedule", {
          leaf: doc.leaf,
          site,
          base_version: baseVersion,
          ...(times.publish_at === null ? {} : { publish_at: times.publish_at }),
          ...(times.unpublish_at === null ? {} : { unpublish_at: times.unpublish_at }),
        });
      });
    } catch (error) {
      if (error instanceof AdminError && error.kind === "validation_failed") {
        const found: ScheduleProblems = {};
        for (const problem of fieldProblems(error)) {
          if (problem.path === "@publish_at") found.publish = tMessage(problem.key, problem.args);
          if (problem.path === "@unpublish_at")
            found.unpublish = tMessage(problem.key, problem.args);
        }
        if (found.publish !== undefined || found.unpublish !== undefined) return found;
      }
      setWorkflowDialog(null);
      onFailure(error);
      return null;
    }
    setWorkflowDialog(null);
    return null;
  };

  const unpublish = async () => {
    try {
      await data.dispatch("leaf_unpublish", {
        leaf: doc.leaf,
        site,
        base_version: form.baseVersion ?? 0,
      });
    } catch (error) {
      setWorkflowDialog(null);
      onFailure(error);
      return;
    }
    setWorkflowDialog(null);
    toasts.success(t("toast.unpublished", { site: siteName }));
  };

  const cancelSchedule = async () => {
    try {
      await data.dispatch("leaf_unschedule", {
        leaf: doc.leaf,
        site,
        base_version: form.baseVersion ?? 0,
      });
    } catch (error) {
      onFailure(error);
      return;
    }
    toasts.success(t("toast.scheduleCancelled"));
  };

  const updateScheduled = async () => {
    const current = doc.schedule;
    if (current === null) return;
    try {
      await form.saveThen(async (baseVersion) => {
        await data.dispatch("leaf_schedule", {
          leaf: doc.leaf,
          site,
          base_version: baseVersion,
          ...(current.publish_at === null ? {} : { publish_at: current.publish_at }),
          ...(current.unpublish_at === null ? {} : { unpublish_at: current.unpublish_at }),
        });
      });
    } catch (error) {
      onFailure(error);
    }
  };

  const previewReason =
    availability === "ok"
      ? undefined
      : t(availability === "no-target" ? "preview.noTarget" : "leaf.create.previewReason");
  // The smallest phones have no room for these beside "Save" and "Publish".
  const inMenu = compact && !readOnly;
  const moreItems: MenuItem[] = inMenu
    ? [
        {
          label: t("leaf.preview"),
          icon: Eye,
          onSelect: () => {
            setPreviewOpen(true);
          },
          ...(previewReason === undefined ? {} : { disabled: true, description: previewReason }),
        },
        {
          label: t("leaf.details"),
          icon: PanelRight,
          onSelect: () => {
            setDetailsOpen(true);
          },
        },
      ]
    : [];
  moreItems.push({
    label: t("leaf.history"),
    icon: HistoryIcon,
    onSelect: () => {
      void router.navigate(`/admin/sites/${site}/leaves/${doc.leaf}/revisions`);
    },
    startsGroup: inMenu,
  });
  if (hasCapability(session, "audit.view")) {
    moreItems.push({
      label: t("leaf.activity"),
      icon: Activity,
      onSelect: () => {
        void router.navigate(`/admin/audit?leaf=${doc.leaf}`);
      },
    });
  }
  const mayCopy = (mayEdit || mayTranslate) && sources.length > 0;
  if (mayCopy) {
    moreItems.push({
      label: t("sites.copyFrom"),
      icon: Copy,
      onSelect: () => {
        setCopying(true);
      },
      startsGroup: true,
    });
  }
  // A leaf of a tree panel moves in that panel's tree; the home leaf never moves.
  const treePanel = panel !== null && panel.kind === "tree" ? panel.handle : null;
  if (mayMove && treePanel !== null && doc.parent !== null) {
    moreItems.push({
      label: t("tree.move"),
      icon: FolderInput,
      onSelect: () => {
        setMoving(true);
      },
      startsGroup: !mayCopy,
    });
  }
  if (mayDelete) {
    moreItems.push({
      label: t("leaf.delete"),
      icon: Trash2,
      onSelect: () => {
        setDeleting(true);
      },
      danger: true,
      startsGroup: true,
    });
  }

  // The bar pinned to the bottom of a phone shows icons, and the names too when they stand alone.
  const dockLabel = readOnly ? undefined : "max-md:sr-only";
  const dockButton = clsx(
    "max-md:border-border-strong max-md:bg-surface",
    readOnly ? "max-md:flex-1" : "max-md:w-control max-md:px-0",
  );

  return (
    <section data-view="leaf.edit" data-loaded="yes" className="flex flex-col">
      <EditorBar
        title={title}
        headingId={headingId}
        lead={
          pane.open ? (
            <a
              href="#preview"
              className="sr-only rounded-md bg-surface px-3 py-2 text-base text-accent focus:not-sr-only focus:absolute focus:left-gutter focus:z-10"
              onClick={(event) => {
                event.preventDefault();
                frameRef.current?.focus();
              }}
            >
              {t("preview.skip")}
            </a>
          ) : null
        }
        meta={
          <>
            <StatusBadge status={doc.status} />
            <span className="inline-flex items-center gap-2 text-sm font-medium text-muted">
              <Icon icon={Globe} name="globe" />
              {siteName}
            </span>
            <AlsoHere presence={presence} />
            <SaveStateText form={form} />
          </>
        }
        actions={
          <>
            {inMenu ? null : (
              <Button
                id={PREVIEW_ID}
                variant="ghost"
                className={clsx("aria-pressed:bg-surface-sunken", dockButton)}
                aria-pressed={availability === "ok" ? pane.open : undefined}
                aria-disabled={availability === "ok" ? undefined : true}
                aria-describedby={availability === "ok" ? undefined : previewReasonId}
                onClick={() => {
                  if (availability === "ok") setPreviewOpen(!pane.open);
                }}
              >
                <Icon icon={Eye} name="eye" />
                <span className={dockLabel}>{t("leaf.preview")}</span>
              </Button>
            )}
            {inMenu || previewReason === undefined ? null : (
              <span id={previewReasonId} className="sr-only">
                {previewReason}
              </span>
            )}
            {inMenu || detailsColumn ? null : (
              <Button
                id={DETAILS_ID}
                className={readOnly ? "max-md:flex-1 md:w-control md:px-0" : "w-control px-0"}
                title={t("leaf.details")}
                aria-haspopup="dialog"
                aria-expanded={detailsOpen}
                onClick={() => {
                  setDetailsOpen(true);
                }}
              >
                <Icon icon={PanelRight} name="panel-right" />
                <span className={readOnly ? "md:sr-only" : "sr-only"}>{t("leaf.details")}</span>
              </Button>
            )}
            {readOnly ? null : (
              <Button
                variant={mayPublish ? "secondary" : "primary"}
                className="max-md:flex-1"
                onClick={() => {
                  void form.saveNow();
                }}
              >
                {t("leaf.save")}
              </Button>
            )}
            {mayPublish && !readOnly ? (
              <PublishControls
                doc={doc}
                dirty={dirty}
                onPublish={publish}
                onSchedule={() => {
                  openSchedule("menu");
                }}
                onUnpublish={() => {
                  setWorkflowDialog("unpublish");
                }}
                onCancelSchedule={() => {
                  void cancelSchedule();
                }}
                {...(publishSites.length >= 2
                  ? {
                      onPublishOnSites: () => {
                        setPublishingOnSites(true);
                      },
                    }
                  : {})}
              />
            ) : null}
          </>
        }
        menu={
          <Menu
            label={t("leaf.more")}
            triggerId={MORE_ID}
            triggerClassName={buttonClass(
              "ghost",
              "w-control px-0! data-popup-open:bg-surface-sunken",
            )}
            trigger={<Icon icon={Ellipsis} name="ellipsis" size={20} />}
            items={moreItems}
            sheetTitle={t("leaf.more")}
          />
        }
      />
      <div className="peer my-4 flex flex-col gap-4 empty:hidden">
        {readOnly ? <Banner>{t("leaf.readOnly", { site: siteName })}</Banner> : null}
        <BackupBanner form={form} />
        <ConflictBanner conflict={conflict} />
      </div>
      <div
        ref={splitRef}
        className={clsx(
          "-mx-gutter -mb-gutter flex items-start border-border-default pb-dock peer-[:not(:empty)]:border-t",
          UNDER_BAR.minHeight,
        )}
      >
        <div
          className={clsx(
            "min-w-0 flex-1 px-gutter pt-4 pb-6",
            // A phone keeps the form as it is under the preview, which covers the screen.
            pane.open && "md:max-xl:hidden",
          )}
        >
          <div className={clsx(!pane.open && "mx-auto max-w-209")}>
            <LeafFormView
              form={form}
              tab={tab}
              onTabChange={onTabChange}
              onRevealSlug={() => {
                if (!detailsColumn) setDetailsOpen(true);
              }}
              slots={slots
                .filter((slot) => slot.kind === "tab")
                .map((slot) => ({
                  value: slot.handle,
                  label: "text" in slot.label ? slot.label.text : "",
                  panel: slotView(slot),
                }))}
              title={title}
              readOnly={readOnly}
              editShared={mayEdit}
              groupName={place?.group.name ?? ""}
              leaf={doc.leaf}
              follow={follow}
            />
            {owned === undefined ? null : (
              <OwnedChildren records={owned} parent={doc.leaf} site={site} schema={schema} />
            )}
          </div>
        </div>
        {pane.open ? (
          <>
            <PreviewSplitter
              width={pane.width}
              container={splitRef}
              onResize={resizePreview}
              className={clsx("sticky max-xl:hidden", UNDER_BAR.top, UNDER_BAR.height)}
            />
            <PreviewPane
              controller={preview}
              title={title}
              device={pane.device}
              liveUrl={
                doc.url !== null && (doc.status === "published" || doc.status === "changed")
                  ? doc.url
                  : null
              }
              onDevice={chooseDevice}
              onClose={() => {
                setPreviewOpen(false);
              }}
              fallbackFocus={layerOpener(PREVIEW_ID)}
              frameRef={frameRef}
              className={
                phone
                  ? "fixed inset-0 z-40"
                  : clsx(
                      "sticky w-full flex-none xl:w-(--preview-width)",
                      UNDER_BAR.top,
                      UNDER_BAR.height,
                    )
              }
              style={{ "--preview-width": `${String(pane.width)}%` } as CSSProperties}
            />
          </>
        ) : null}
        <DetailsPanel
          column={detailsColumn}
          open={detailsOpen}
          onClose={closeDetails}
          fallbackFocus={layerOpener(DETAILS_ID)}
        >
          <StatusSection
            doc={doc}
            siteName={siteName}
            mayPublish={mayPublish}
            readOnly={readOnly}
            onChangeSchedule={() => {
              openSchedule("card");
            }}
            onCancelSchedule={() => {
              void cancelSchedule();
            }}
            onUpdateScheduled={() => {
              void updateScheduled();
            }}
          />
          {routable ? (
            <DetailsSection title={t("details.url")} data-section="url">
              <SlugField
                form={form}
                parentPath={parentPath}
                clash={
                  doc.route_clash && doc.slug !== null
                    ? { slug: doc.slug, route: doc.route_clash }
                    : undefined
                }
                disabled={readOnly}
                action={
                  doc.url !== null && (doc.status === "published" || doc.status === "changed") ? (
                    <DocumentLink
                      href={doc.url}
                      target="_blank"
                      rel="noreferrer"
                      className="inline-flex min-h-6 items-center text-base font-medium"
                    >
                      {t("leaf.viewLive")}
                    </DocumentLink>
                  ) : undefined
                }
              />
            </DetailsSection>
          ) : null}
          <SitesSection
            site={site}
            access={access}
            hasProblems={hasProblems}
            dirty={dirty}
            options={{ doc, title, data, toasts, schema, onError: onFailure }}
          />
          <HistorySection
            count={revisionCount}
            revisions={recentRevisions}
            href={`/admin/sites/${site}/leaves/${doc.leaf}/revisions`}
          />
          {slots.filter((slot) => slot.kind === "card").map(slotView)}
        </DetailsPanel>
      </div>
      <Guard form={form} title={title} />
      <LeafConflictDialogs
        conflict={conflict}
        form={form}
        schema={schema}
        language={language}
        goTo={panel === null ? siteName : pickLabel(panel.label, language)}
        onGoTo={() => {
          router.setGuard(null);
          // A leaf in no panel: its site, as after a delete.
          void router.navigate(
            panel === null ? `/admin/sites/${site}` : panelUrl(site, panel.handle),
          );
        }}
      />
      {mayPublish ? (
        <>
          <UnpublishDialog
            open={workflowDialog === "unpublish"}
            title={title}
            siteName={siteName}
            onClose={() => {
              setWorkflowDialog(null);
            }}
            onConfirm={unpublish}
          />
          <ScheduleDialog
            open={workflowDialog === "schedule"}
            initial={{
              publish_at: doc.schedule?.publish_at ?? null,
              unpublish_at: doc.schedule?.unpublish_at ?? null,
            }}
            publishRequired={!(doc.status === "published" && !dirty)}
            onClose={() => {
              setWorkflowDialog(null);
            }}
            onSubmit={schedule}
            {...(scheduleFocus === "card" ? { finalFocus: () => null } : {})}
          />
        </>
      ) : null}
      {publishingOnSites ? (
        <Suspense fallback={null}>
          <PublishOnSitesDialog
            key={[doc.leaf, site, ...publishSites].join(":")}
            doc={doc}
            site={site}
            sites={publishSites}
            title={title}
            dirty={dirty}
            onClose={() => {
              setPublishingOnSites(false);
            }}
          />
        </Suspense>
      ) : null}
      {copying ? (
        <CopyFromSiteDialog
          open
          leaf={doc.leaf}
          site={site}
          sources={sources}
          baseVersion={form.baseVersion}
          dirty={dirty}
          data={data}
          schema={schema}
          onStale={(error) => {
            void conflict.stale(error);
          }}
          ownWrite={(write, versionOf) => conflict.ownWrite(write, versionOf)}
          onClose={() => {
            setCopying(false);
          }}
        />
      ) : null}
      {moving && treePanel !== null ? (
        <MoveLeafDialog
          doc={doc}
          site={site}
          panel={treePanel}
          onClose={() => {
            setMoving(false);
          }}
        />
      ) : null}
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
 * The edit screen on a site where the leaf is not enabled: the title from the first site that has
 * one, "Disabled", and "Enable on {site}" for publishers.
 */
function DisabledState({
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
  const data = useData();
  const router = useAdminRouter();
  const toasts = useToasts();
  const sessionStore = useSessionStore();
  const [enabling, setEnabling] = useState(false);
  const access = accessOf(props);
  const siteName = siteOf(schema, site)?.site.name ?? site;
  const elsewhere = doc.localizations.find(
    (entry) => entry.state === "enabled" && entry.site !== site,
  );
  const elsewhereName =
    elsewhere === undefined ? null : (siteOf(schema, elsewhere.site)?.site.name ?? null);
  const title = doc.title === "" ? t("common.untitled") : doc.title;
  const own = doc.localizations.find((entry) => entry.site === site);
  const headingId = useId();
  const options = {
    doc,
    title,
    data,
    toasts,
    schema,
    onError: failureHandler(toasts, null, data, sessionStore, () => router.reload()),
  };
  return (
    <section data-view="leaf.edit" data-loaded="yes" className="flex flex-col gap-4">
      <ActionBar role="group" aria-labelledby={headingId}>
        <ScreenHeading id={headingId} title={title} />
        <StatusBadge status={doc.status} />
        <span className="text-base text-muted">{siteName}</span>
      </ActionBar>
      <div className="flex flex-col items-start gap-2">
        <p className="text-base text-text">{t("sites.notEnabled", { site: siteName })}</p>
        {holds(access, site, "publish") ? (
          <Button
            variant="primary"
            onClick={() => {
              if (own?.state === "disabled") void enableKept(options, site);
              else setEnabling(true);
            }}
          >
            {t("sites.enable", { site: siteName })}
          </Button>
        ) : null}
        {elsewhere === undefined || elsewhereName === null ? null : (
          <Link to={`/admin/sites/${elsewhere.site}/leaves/${doc.leaf}`} className="leading-6">
            {t("sites.openVersion", { site: elsewhereName })}
          </Link>
        )}
      </div>
      {enabling ? (
        <EnableDialog
          open
          site={site}
          sources={sourceSites(doc, access, site)}
          options={options}
          onClose={() => {
            setEnabling(false);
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
  if (doc.status === "disabled") {
    return <DisabledState doc={doc} site={site} schema={schema} props={props} />;
  }
  return <Editor doc={doc} site={site} schema={schema} props={props} />;
}

import { ActionBar } from "../app/ActionBar";
import { useEffect, useMemo, useRef, useState } from "react";
import { hasCapability } from "../app/access";
import { useAdminRouter } from "../app/adminRouter";
import { AssetThumb } from "../app/AssetThumb";
import { ScreenHeading } from "../app/ScreenHeading";
import { UsageList, usageLabel } from "../app/UsageList";
import type { ViewProps } from "../app/views";
import { useData } from "../data/context";
import type { ReadAssetUsagesOutput } from "../data/contract.gen";
import { AdminError } from "../data/errors";
import { siteOf, useSchema } from "../data/schema";
import { useSession } from "../data/session";
import { AssetMetaForm, libraryUrl } from "../form/asset/AssetForm";
import { FocalPointEditor, type CropPreview } from "../form/asset/FocalPoint";
import {
  createAssetForm,
  useAssetForm,
  useAssetFormState,
  type AssetDoc,
} from "../form/asset/model";
import { useUnsavedGuard } from "../form/guard";
import { t, tEnum, useLanguage } from "../i18n";
import { formatDate, formatDimensions, formatFileSize } from "../i18n/format";
import { isShortcut, modalOpen } from "../lib/shortcuts";
import { actorName } from "../state/conflict";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import { useToasts } from "../ui/Toast";

type Usages = ReadAssetUsagesOutput.Root;

const NO_USAGES: Usages = { total: 0, hidden: 0, items: [] };

/** The view `asset.detail`: an asset's focal point, metadata per site, usage and deletion. */
export default function View({ props }: ViewProps) {
  const asset = props["asset"] as AssetDoc | undefined;
  const usages = (props["usages"] ?? NO_USAGES) as Usages;
  const preview = (props["preview"] ?? null) as string | null;
  if (asset === undefined) return null;
  return <Detail asset={asset} usages={usages} preview={preview} />;
}

/**
 * The links to the leaves that use an asset: "{title} · {site} · {field paths}", the paths labelled
 * by their schema paths, so they render at once without reading any document; the first 20, then
 * "and {count} more".
 */
function UsageLinks({ items }: { items: Usages["items"] }) {
  const schema = useSchema();
  const language = useLanguage();
  const siteName = (handle: string) =>
    (schema === null ? null : siteOf(schema, handle))?.site.name ?? handle;
  return (
    <UsageList
      entries={items.map((item) => {
        const labels = [
          ...new Set(
            item.schema_paths.map((path) => usageLabel(schema, item.content_type, path, language)),
          ),
        ];
        const title = item.title === "" ? t("common.untitled") : item.title;
        return {
          key: `${item.leaf}-${item.site}`,
          to: `/admin/sites/${item.site}/leaves/${item.leaf}`,
          label: `${title} · ${siteName(item.site)} · ${labels.join(", ")}`,
        };
      })}
    />
  );
}

function Detail({
  asset,
  usages,
  preview,
}: {
  asset: AssetDoc;
  usages: Usages;
  /** The image of the focal point editor: the original fitted inside 1600 × 800 (4.3). */
  preview: string | null;
}) {
  const data = useData();
  const router = useAdminRouter();
  const session = useSession();
  const toasts = useToasts();
  const form = useAssetForm(() =>
    createAssetForm({
      asset,
      data,
      toasts,
      onSaved: () => {
        toasts.success(t("asset.saved"));
      },
      onNoChanges: () => {
        toasts.success(t("toast.noChanges"));
      },
      onFailed: (_error, retry) => {
        toasts.persistent(t("toast.saveFailed"), retry);
      },
    }),
  );
  // The screen reloads after each action: a newer copy becomes the base of a clean form.
  useEffect(() => {
    form.load(asset);
  }, [form, asset]);

  const dirty = useAssetFormState(form, (state) => state.dirty);
  const focal = useAssetFormState(form, (state) => state.values.focal_point);
  const guard = useUnsavedGuard(dirty, asset.filename);
  const mayEdit = hasCapability(session, "assets.edit");
  const mayDelete = hasCapability(session, "assets.delete");

  // Mod+S saves, wherever focus is on the screen; a dialog over the screen keeps the key from it.
  useEffect(() => {
    if (!mayEdit) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isShortcut(event, "s")) return;
      event.preventDefault();
      if (!modalOpen()) void form.save();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [form, mayEdit]);

  const previews: CropPreview[] = useMemo(
    () =>
      (asset.transforms ?? []).flatMap((transform) =>
        transform.declared.width === null || transform.declared.height === null
          ? []
          : [
              {
                handle: transform.transform,
                width: transform.declared.width,
                height: transform.declared.height,
              },
            ],
      ),
    [asset.transforms],
  );

  const [deleting, setDeleting] = useState<"confirm" | "blocked" | null>(null);
  // The "can't be deleted" dialog lists the usages of "Used in", unless a refused delete brought
  // newer ones.
  const [fresh, setFresh] = useState<Usages | null>(null);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const blocked = fresh ?? usages;

  const startDelete = () => {
    if (usages.total > 0) {
      setFresh(null);
      setDeleting("blocked");
    } else {
      setDeleting("confirm");
    }
  };
  const confirmDelete = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await data.dispatch("asset_delete", { asset: asset.id });
      setDeleting(null);
      await router.navigate(libraryUrl(asset.folder));
      toasts.success(t("asset.trash.done", { filename: asset.filename }), {
        label: t("trash.view"),
        onClick: () => {
          void router.navigate("/admin/trash");
        },
      });
    } catch (error) {
      if (error instanceof AdminError && error.kind === "in_use") {
        setFresh(await data.read("asset_usages", { asset: asset.id }).catch(() => null));
        setDeleting("blocked");
      } else {
        setDeleting(null);
        toasts.error(t("error.actionFailed"));
      }
    } finally {
      setBusy(false);
    }
  };

  const copyUrl = async () => {
    try {
      await navigator.clipboard.writeText(asset.url);
      toasts.success(t("asset.urlCopied"));
    } catch {
      toasts.error(t("error.actionFailed"));
    }
  };

  const image = asset.kind === "image" && focal !== null;
  return (
    <section className="flex flex-col gap-6">
      <ActionBar className="justify-between">
        <ScreenHeading title={asset.filename} />
        {mayDelete ? (
          <Button variant="danger" onClick={startDelete}>
            {t("asset.delete")}
          </Button>
        ) : null}
      </ActionBar>

      <div className="grid gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <div>
          {image ? (
            <FocalPointEditor
              // The screen's bounded preview, sharp at density 2: the original can be 50 MB.
              src={preview ?? asset.thumbnail_url ?? asset.url}
              // The preview is made on its first request, which the server can refuse or fail.
              fallbackSrc={asset.thumbnail_url}
              previewSrc={asset.thumbnail_url ?? asset.url}
              alt={asset.filename}
              value={focal}
              disabled={!mayEdit}
              previews={previews}
              onChange={(point) => {
                form.set("focal_point", point);
              }}
            />
          ) : (
            <AssetThumb
              url={asset.thumbnail_url}
              alt={asset.filename}
              kind={asset.kind}
              className="h-48 w-full rounded-md"
            />
          )}
        </div>

        <div className="flex flex-col gap-6">
          <AssetMetaForm
            form={form}
            idPrefix="asset"
            exit={t("conflict.trashed.goTo", { panel: t("nav.assets") })}
            onExit={() => {
              // The asset is in the trash: its edits cannot be saved, so nothing guards them.
              router.setGuard(null);
              void router.navigate(libraryUrl(asset.folder));
            }}
          />

          <Card className="flex flex-col gap-2">
            <h2 className="text-base font-semibold text-text">{t("asset.info")}</h2>
            <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-base">
              <dt className="text-muted">{t("assets.col.type")}</dt>
              <dd className="text-text">{tEnum("asset.type", asset.kind)}</dd>
              <dt className="text-muted">{t("assets.col.size")}</dt>
              <dd className="text-text">{formatFileSize(asset.size)}</dd>
              <dt className="text-muted">{t("assets.col.dimensions")}</dt>
              <dd className="text-text">
                {asset.width === null || asset.height === null
                  ? "—"
                  : formatDimensions(asset.width, asset.height)}
              </dd>
            </dl>
            <p className="text-sm text-muted">
              {t("asset.uploaded", {
                date: formatDate(asset.created_at),
                name: actorName(asset.uploaded_by),
              })}
            </p>
            <div>
              <Button
                onClick={() => {
                  void copyUrl();
                }}
              >
                {t("asset.copyUrl")}
              </Button>
            </div>
          </Card>

          <div className="flex flex-col gap-2">
            <h2 className="text-base font-semibold text-text">
              {t("assets.usedIn", { n: usages.total })}
            </h2>
            {usages.total === 0 ? (
              <p className="text-base text-muted">{t("asset.notUsed")}</p>
            ) : (
              <UsageLinks items={usages.items} />
            )}
          </div>
        </div>
      </div>

      <AlertDialog
        open={deleting === "confirm"}
        onOpenChange={(open) => {
          if (!open) setDeleting(null);
        }}
        title={t("asset.trash.title", { filename: asset.filename })}
        description={t("asset.trash.text")}
        initialFocus={cancelRef}
      >
        <Button
          variant="danger"
          busy={busy}
          onClick={() => {
            void confirmDelete();
          }}
        >
          {t("common.moveToTrash")}
        </Button>
        <Button
          ref={cancelRef}
          onClick={() => {
            setDeleting(null);
          }}
        >
          {t("common.cancel")}
        </Button>
      </AlertDialog>
      <AlertDialog
        open={deleting === "blocked"}
        onOpenChange={(open) => {
          if (!open) setDeleting(null);
        }}
        title={t("asset.cantDelete", { filename: asset.filename })}
        description={t("asset.usedPlaces", { n: blocked.total })}
        initialFocus={closeRef}
        body={<UsageLinks items={blocked.items} />}
      >
        <Button
          ref={closeRef}
          onClick={() => {
            setDeleting(null);
          }}
        >
          {t("common.close")}
        </Button>
      </AlertDialog>
      {guard}
    </section>
  );
}

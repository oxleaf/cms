import { useEffect, useMemo, useRef, useState } from "react";
import { hasCapability } from "../app/access";
import { useAdminRouter } from "../app/adminRouter";
import { AssetThumb } from "../app/AssetThumb";
import { usageLabel, withDocuments, type UsageRow } from "../app/DeleteLeafDialog";
import { ScreenHeading } from "../app/ScreenHeading";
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
import { actorName } from "../state/conflict";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import { Link } from "../ui/Link";
import { useToasts } from "../ui/Toast";

type Usages = ReadAssetUsagesOutput.Root;

const NO_USAGES: Usages = { total: 0, hidden: 0, items: [] };

/** The view `asset.detail`: an asset's focal point, metadata per site, usage and deletion. */
export default function View({ props }: ViewProps) {
  const asset = props["asset"] as AssetDoc | undefined;
  const usages = (props["usages"] ?? NO_USAGES) as Usages;
  if (asset === undefined) return null;
  return <Detail asset={asset} usages={usages} />;
}

/** Whether two answers of `asset_usages` list the same usages. */
function sameUsages(first: Usages | null, second: Usages | null): boolean {
  if (first === null || second === null) return first === second;
  return (
    first.total === second.total && JSON.stringify(first.items) === JSON.stringify(second.items)
  );
}

/**
 * The usage rows of `asset_usages`, with the documents their labels need; nothing is read for
 * `null`. A reload that brings the same usages (after a save) reads no document again.
 */
function useUsageRows(usages: Usages | null): UsageRow[] | null {
  const data = useData();
  const [shown, setShown] = useState(usages);
  if (shown !== usages && !sameUsages(shown, usages)) setShown(usages);
  const [loaded, setLoaded] = useState<{ of: Usages; rows: UsageRow[] } | null>(null);
  useEffect(() => {
    if (shown === null) return undefined;
    let active = true;
    const plain: UsageRow[] = shown.items.map((item) => ({
      leaf: item.leaf,
      site: item.site,
      title: item.title,
      content_type: item.content_type,
      paths: item.field_paths.map((path) => ({ field_path: path, in_draft: item.in_draft })),
    }));
    void withDocuments(data, plain).then((rows) => {
      if (active) setLoaded({ of: shown, rows });
    });
    return () => {
      active = false;
    };
  }, [shown, data]);
  return shown !== null && loaded?.of === shown ? loaded.rows : null;
}

/** The links to the leaves that use an asset: "{title} · {site} · {field paths}". */
function UsageLinks({ rows }: { rows: readonly UsageRow[] }) {
  const schema = useSchema();
  const language = useLanguage();
  const siteName = (handle: string) =>
    (schema === null ? null : siteOf(schema, handle))?.site.name ?? handle;
  return (
    <ul className="flex flex-col gap-1">
      {rows.map((row) => {
        const labels = [
          ...new Set(row.paths.map((path) => usageLabel(schema, row, path.field_path, language))),
        ];
        const title = row.title === "" ? t("common.untitled") : row.title;
        return (
          <li key={`${row.leaf}-${row.site}`}>
            <Link to={`/admin/sites/${row.site}/leaves/${row.leaf}`}>
              {`${title} · ${siteName(row.site)} · ${labels.join(", ")}`}
            </Link>
          </li>
        );
      })}
    </ul>
  );
}

function Detail({ asset, usages }: { asset: AssetDoc; usages: Usages }) {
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
  const rows = useUsageRows(usages);
  const mayEdit = hasCapability(session, "assets.edit");
  const mayDelete = hasCapability(session, "assets.delete");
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
  // The "can't be deleted" dialog lists the rows of "Used in", unless a refused delete brought
  // newer usages, whose rows are read only while it is open.
  const [fresh, setFresh] = useState<Usages | null>(null);
  const [busy, setBusy] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const freshRows = useUsageRows(deleting === "blocked" ? fresh : null);
  const blocked = fresh ?? usages;
  const blockedRows = fresh === null ? rows : freshRows;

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
      <div className="flex items-center justify-between gap-4">
        <ScreenHeading title={asset.filename} />
        {mayDelete ? (
          <Button variant="danger" onClick={startDelete}>
            {t("asset.delete")}
          </Button>
        ) : null}
      </div>

      <div className="grid gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <div>
          {image ? (
            <FocalPointEditor
              // The built-in thumbnail (480 × 480, the whole image): the original can be 50 MB.
              src={asset.thumbnail_url ?? asset.url}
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
            ) : rows === null ? (
              <p aria-busy="true" className="text-base text-muted" />
            ) : (
              <UsageLinks rows={rows} />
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
        body={blockedRows === null ? undefined : <UsageLinks rows={blockedRows} />}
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

import { AssetsEmptyDrawing } from "../ui/drawings/AssetsEmptyDrawing";
import { EmptyState } from "../ui/EmptyState";
import { ActionBar } from "../app/ActionBar";
import { TriangleAlert } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type DragEvent } from "react";
import { hasCapability } from "../app/access";
import { runAction } from "../app/actions";
import { useAdminRouter } from "../app/adminRouter";
import {
  BulkTrashAssetsDialog,
  folderLabel,
  MoveAssetsDialog,
  NewFolderDialog,
  type SelectedAsset,
} from "../app/AssetDialogs";
import { AssetThumb } from "../app/AssetThumb";
import { useCurrentSite } from "../app/currentSite";
import { ASSET_DRAG_TYPE, FolderTree, foldersOf, type FolderRow } from "../app/FolderTree";
import { searchOf } from "../app/panelQuery";
import { ScreenHeading } from "../app/ScreenHeading";
import { useUploadQueue } from "../app/uploads";
import { UploadsPanel } from "../app/UploadsPanel";
import type { ViewProps } from "../app/views";
import { useData } from "../data/context";
import type { ReadAssetListOutput } from "../data/contract.gen";
import { runBulk } from "../data/bulk";
import { siteOf, useSchema } from "../data/schema";
import { useSession, useSessionStore } from "../data/session";
import { t, tEnum } from "../i18n";
import { formatDate, formatDimensions, formatFileSize } from "../i18n/format";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Checkbox";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import type { MenuItem } from "../ui/Menu";
import { Pagination } from "../ui/Pagination";
import { RadioGroup } from "../ui/RadioGroup";
import { SearchInput } from "../ui/SearchInput";
import { Select, type SelectOption } from "../ui/Select";
import { Table, Td, Th } from "../ui/Table";
import { useToasts } from "../ui/Toast";

/** An asset as `asset_list` lists it. */
export type AssetRow = ReadAssetListOutput.AssetView;

const NO_ROWS: ReadAssetListOutput.Root = { items: [], total: 0, page: 1, per_page: 50 };
const NO_SELECTION: ReadonlySet<string> = new Set();
const ALL = "all";
const KINDS = ["image", "document", "video", "other"] as const;

/** Whether a drag carries files. */
function hasFiles(event: DragEvent): boolean {
  return event.dataTransfer.types.includes("Files");
}

/** The alt text of an asset on a site; "" when it has none there. */
export function altOn(asset: AssetRow, site: string | null): string {
  if (site === null) return "";
  return asset.meta[site]?.alt ?? "";
}

/** The view `assets`: the install-wide library with its folders, filters, uploads and bulk bar. */
export default function View({ props }: ViewProps) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const data = useData();
  const schema = useSchema();
  const session = useSession();
  const sessionStore = useSessionStore();
  const toasts = useToasts();
  const place = useCurrentSite();
  const site = place?.site.handle ?? null;
  const query = screen.query;
  const folder = query["folder"] ?? null;
  const view = query["view"] === "list" ? "list" : "grid";
  const rows = useMemo(() => (props["rows"] ?? NO_ROWS) as ReadAssetListOutput.Root, [props]);
  const folders = useMemo(() => foldersOf(props["folders"]), [props]);
  const mayUpload = hasCapability(session, "assets.upload");
  const mayEdit = hasCapability(session, "assets.edit");
  const mayDelete = hasCapability(session, "assets.delete");

  const navigate = (next: Record<string, string>) => {
    void router.navigate(`/admin/assets${searchOf(next)}`, { replace: true });
  };
  const setFilter = (name: string, value: string | null) => {
    // The filter keeps its place in the query; an empty one and the page leave it.
    const next = { ...query, [name]: value ?? "" };
    navigate(
      Object.fromEntries(
        Object.entries(next).filter(
          ([key, current]) => key !== "page" && (key !== name || current !== ""),
        ),
      ),
    );
  };
  const openFolder = (path: string | null) => {
    setFilter("folder", path);
  };

  // Search: 250 ms after the last keystroke, from page 1.
  const [text, setText] = useState(query["q"] ?? "");
  const sent = useRef(query["q"] ?? "");
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    const q = query["q"] ?? "";
    if (q !== sent.current) {
      sent.current = q;
      setText(q);
    }
  }, [query]);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );
  const onSearch = (value: string) => {
    setText(value);
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      sent.current = value.trim();
      setFilter("q", value.trim());
    }, PICKER_SEARCH_DEBOUNCE_MS);
  };

  const filtered = ["q", "type", "missing_alt"].some((name) => (query[name] ?? "") !== "");
  const clearFilters = () => {
    const next: Record<string, string> = {};
    if (folder !== null) next["folder"] = folder;
    if (query["view"] !== undefined) next["view"] = query["view"];
    sent.current = "";
    setText("");
    navigate(next);
  };

  // The selection is of the rows it was made on: a new page, another filter or a reload clears it.
  const [selection, setSelection] = useState<{
    rows: ReadAssetListOutput.Root;
    ids: ReadonlySet<string>;
  }>({ rows, ids: NO_SELECTION });
  const selected = selection.rows === rows ? selection.ids : NO_SELECTION;
  const setSelected = (ids: ReadonlySet<string>) => {
    setSelection({ rows, ids });
  };
  const toggleSelected = (id: string, checked: boolean) => {
    const next = new Set(selected);
    if (checked) next.add(id);
    else next.delete(id);
    setSelected(next);
  };
  const selectedAssets: SelectedAsset[] = rows.items
    .filter((row) => selected.has(row.id))
    .map((row) => ({ id: row.id, filename: row.filename }));
  const [dialog, setDialog] = useState<"move" | "trash" | "folder" | null>(null);

  // Uploads go into the folder shown; finished files reload the screen together (uploads.ts).
  const { queue, rows: uploads } = useUploadQueue({
    data,
    settings: schema?.assets ?? null,
  });
  const fileInput = useRef<HTMLInputElement>(null);
  const addFiles = (files: readonly File[]) => {
    if (!mayUpload || files.length === 0) return;
    queue.add(files, folder ?? "");
  };
  const [dragging, setDragging] = useState(false);
  const dropzone = mayUpload
    ? {
        onDragEnter: (event: DragEvent) => {
          if (!hasFiles(event)) return;
          event.preventDefault();
          setDragging(true);
        },
        onDragOver: (event: DragEvent) => {
          if (!hasFiles(event)) return;
          event.preventDefault();
        },
      }
    : {};

  const moveDropped = async (target: string, ids: readonly string[]) => {
    if (!mayEdit) return;
    const result = await runBulk(ids, (id) =>
      data.dispatch("asset_move", { asset: id, folder: target }),
    );
    if (result.succeeded.length > 0) {
      toasts.success(
        t("assets.move.done", { n: result.succeeded.length, folder: folderLabel(target) }),
      );
    }
    if (result.failed.length > 0) toasts.error(t("error.actionFailed"));
  };

  // "Delete folder" needs `assets.upload` (assets.md TC-ASSETS-07): without it, no folder menu.
  const folderActions = (row: FolderRow): readonly MenuItem[] => {
    const empty = row.asset_count === 0 && row.folder_count === 0;
    return [
      {
        label: t("assets.deleteFolder"),
        disabled: !empty,
        ...(empty ? {} : { description: t("assets.folderNotEmpty") }),
        onSelect: () => {
          void (async () => {
            const done = await runAction({
              data,
              session: sessionStore,
              toasts,
              perform: () => data.dispatch("folder_delete", { folder: row.path }),
              successText: () => t("assets.folderDeleted", { folder: row.path }),
            });
            const open = folder?.toLowerCase();
            const gone = row.path.toLowerCase();
            if (
              done !== undefined &&
              open !== undefined &&
              (open === gone || open.startsWith(`${gone}/`))
            ) {
              openFolder(null);
            }
          })();
        },
      },
    ];
  };

  // Subfolder cards show while no filter narrows the assets.
  const subfolders = filtered
    ? []
    : folders.filter((row) => row.parent.toLowerCase() === (folder ?? "").toLowerCase());
  const siteName = place?.site.name ?? "";
  const missingAltOptions: SelectOption<string>[] = [
    { value: ALL, label: t("assets.off") },
    ...(session?.access.sites ?? []).flatMap((entry) => {
      const at = schema === null ? null : siteOf(schema, entry.site);
      return at === null
        ? []
        : [{ value: entry.site, label: `${at.group.name} – ${at.site.name}` }];
    }),
  ];
  const typeOptions: SelectOption<string>[] = [
    { value: ALL, label: t("assets.kind.all") },
    ...KINDS.map((kind) => ({ value: kind, label: t(`assets.kind.${kind}`) })),
  ];

  const pages = Math.max(1, Math.ceil(rows.total / Math.max(1, rows.per_page)));
  const from = rows.total === 0 ? 0 : (rows.page - 1) * rows.per_page + 1;
  const to = from === 0 ? 0 : from + rows.items.length - 1;
  const goToPage = (page: number) => {
    const next = { ...query };
    if (page <= 1) delete next["page"];
    else next["page"] = String(page);
    navigate(next);
  };

  const missingAlt = (row: AssetRow) => row.kind === "image" && altOn(row, site) === "";
  const dragStart = (event: DragEvent, row: AssetRow) => {
    if (!mayEdit) return;
    const ids = selected.has(row.id) ? [...selected] : [row.id];
    event.dataTransfer.setData(ASSET_DRAG_TYPE, ids.join(","));
    event.dataTransfer.effectAllowed = "move";
  };

  const uploadButton = mayUpload ? (
    <Button
      variant="primary"
      onClick={() => {
        fileInput.current?.click();
      }}
    >
      {t("assets.upload")}
    </Button>
  ) : null;

  return (
    <section className="relative flex flex-col gap-4" {...dropzone}>
      <ActionBar className="justify-between">
        <ScreenHeading title={t("nav.assets")} />
        {mayUpload ? (
          <div className="flex items-center gap-2">
            <Button
              onClick={() => {
                setDialog("folder");
              }}
            >
              {t("assets.newFolder")}
            </Button>
            {uploadButton}
            <input
              ref={fileInput}
              type="file"
              multiple
              hidden
              onChange={(event) => {
                addFiles([...(event.target.files ?? [])]);
                event.target.value = "";
              }}
            />
          </div>
        ) : null}
      </ActionBar>

      <div className="flex gap-6">
        <aside className="w-56 shrink-0">
          <FolderTree
            folders={folders}
            selected={folder}
            onSelect={openFolder}
            {...(mayUpload ? { actions: folderActions } : {})}
            onDropAssets={(target, ids) => {
              void moveDropped(target, ids);
            }}
          />
        </aside>

        <div className="flex min-w-0 flex-1 flex-col gap-4">
          <div className="flex flex-wrap items-end gap-3">
            <SearchInput
              label={t("assets.search")}
              value={text}
              onChange={(event) => {
                onSearch(event.target.value);
              }}
            />
            <Select
              label={t("assets.type")}
              value={query["type"] !== undefined && query["type"] !== "" ? query["type"] : ALL}
              options={typeOptions}
              onValueChange={(value) => {
                setFilter("type", value === ALL ? null : value);
              }}
            />
            <Select
              label={t("assets.missingAlt")}
              value={
                query["missing_alt"] !== undefined && query["missing_alt"] !== ""
                  ? query["missing_alt"]
                  : ALL
              }
              options={missingAltOptions}
              onValueChange={(value) => {
                setFilter("missing_alt", value === ALL ? null : value);
              }}
            />
            <RadioGroup
              label={t("assets.view")}
              value={view}
              options={[
                { value: "grid", label: t("assets.grid") },
                { value: "list", label: t("assets.list") },
              ]}
              onValueChange={(value) => {
                const next = { ...query };
                if (value === "grid") delete next["view"];
                else next["view"] = value;
                navigate(next);
              }}
            />
          </div>

          {rows.total === 0 && subfolders.length === 0 ? (
            filtered ? (
              <div className="flex flex-col items-start gap-3 py-8">
                <p className="text-base text-text">{t("assets.filteredEmpty")}</p>
                <Button onClick={clearFilters}>{t("list.clearFilters")}</Button>
              </div>
            ) : (
              <EmptyState
                drawing={<AssetsEmptyDrawing />}
                heading={<p className="text-xl font-semibold text-text">{t("assets.empty")}</p>}
              >
                {uploadButton}
              </EmptyState>
            )
          ) : (
            <>
              <p className="text-base text-muted">
                {t("list.range", { from, to, total: rows.total })}
              </p>
              {selected.size > 0 ? (
                <div
                  role="toolbar"
                  aria-label={t("list.bulkActions")}
                  className="flex items-center gap-2 rounded-md border border-border-default bg-surface px-3 py-2"
                >
                  <span className="mr-2 text-base font-medium text-text">
                    {t("list.selected", { n: selected.size })}
                  </span>
                  {mayEdit ? (
                    <Button
                      onClick={() => {
                        setDialog("move");
                      }}
                    >
                      {t("assets.moveTo")}
                    </Button>
                  ) : null}
                  {mayDelete ? (
                    <Button
                      onClick={() => {
                        setDialog("trash");
                      }}
                    >
                      {t("leaf.delete")}
                    </Button>
                  ) : null}
                  <Button
                    variant="ghost"
                    onClick={() => {
                      setSelected(new Set());
                    }}
                  >
                    {t("list.clearSelection")}
                  </Button>
                </div>
              ) : null}

              {view === "grid" ? (
                <>
                  {subfolders.length === 0 ? null : (
                    <ul aria-label={t("assets.subfolders")} className="flex flex-wrap gap-3">
                      {subfolders.map((row) => (
                        <li key={row.path}>
                          <Link
                            to={`/admin/assets${searchOf({ ...query, folder: row.path, page: "" })}`}
                            className="flex h-10 items-center rounded-md border border-border-default bg-surface px-3 text-text"
                          >
                            {row.name}
                          </Link>
                        </li>
                      ))}
                    </ul>
                  )}
                  {rows.items.length === 0 ? null : (
                    <ul
                      aria-label={t("nav.assets")}
                      className="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-3"
                    >
                      {rows.items.map((row) => (
                        <li
                          key={row.id}
                          draggable={mayEdit}
                          onDragStart={(event) => {
                            dragStart(event, row);
                          }}
                          className="flex flex-col gap-2 rounded-md border border-border-default bg-surface p-2"
                        >
                          <AssetThumb
                            url={row.thumbnail_url}
                            alt={altOn(row, site) === "" ? row.filename : altOn(row, site)}
                            kind={row.kind}
                            className="h-28 w-full rounded-sm"
                          />
                          <div className="flex items-center gap-2">
                            <Checkbox
                              label={t("list.selectRow", { title: row.filename })}
                              checked={selected.has(row.id)}
                              onCheckedChange={(checked) => {
                                toggleSelected(row.id, checked);
                              }}
                            />
                            <Link
                              to={`/admin/assets/${row.id}`}
                              className="min-w-0 truncate text-sm text-text"
                            >
                              {row.filename}
                            </Link>
                          </div>
                          {missingAlt(row) ? (
                            <span className="flex items-center gap-1 text-sm text-warning">
                              <Icon icon={TriangleAlert} name="warning" />
                              {t("assets.missingAlt")}
                            </span>
                          ) : null}
                        </li>
                      ))}
                    </ul>
                  )}
                </>
              ) : (
                <Table caption={t("nav.assets")}>
                  <thead>
                    <tr>
                      <Th>{t("assets.col.preview")}</Th>
                      <Th>{t("assets.col.filename")}</Th>
                      <Th>{t("assets.col.folder")}</Th>
                      <Th>{t("assets.col.type")}</Th>
                      <Th>{t("assets.col.size")}</Th>
                      <Th>{t("assets.col.dimensions")}</Th>
                      <Th>{t("assets.altColumn", { site: siteName })}</Th>
                      <Th>{t("assets.col.uploaded")}</Th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.items.map((row) => (
                      <tr key={row.id}>
                        <Td>
                          <span className="flex items-center gap-2">
                            <Checkbox
                              label={t("list.selectRow", { title: row.filename })}
                              checked={selected.has(row.id)}
                              onCheckedChange={(checked) => {
                                toggleSelected(row.id, checked);
                              }}
                            />
                            <AssetThumb
                              url={row.thumbnail_url}
                              alt={altOn(row, site) === "" ? row.filename : altOn(row, site)}
                              kind={row.kind}
                              className="size-10 rounded-sm"
                            />
                          </span>
                        </Td>
                        <Td>
                          <Link to={`/admin/assets/${row.id}`} className="text-text">
                            {row.filename}
                          </Link>
                        </Td>
                        <Td className="text-text">{folderLabel(row.folder)}</Td>
                        <Td className="text-text">{tEnum("asset.type", row.kind)}</Td>
                        <Td className="text-text">{formatFileSize(row.size)}</Td>
                        <Td className="text-text">
                          {row.width === null || row.height === null
                            ? "—"
                            : formatDimensions(row.width, row.height)}
                        </Td>
                        <Td className="text-text">
                          {altOn(row, site) === "" ? "—" : altOn(row, site)}
                        </Td>
                        <Td className="text-text">{formatDate(row.created_at)}</Td>
                      </tr>
                    ))}
                  </tbody>
                </Table>
              )}

              {rows.total > rows.per_page ? (
                <Pagination
                  label={t("list.pagination")}
                  previousLabel={t("list.previousPage")}
                  nextLabel={t("list.nextPage")}
                  pageText={t("list.pageOf", { page: rows.page, pages })}
                  hasPrevious={rows.page > 1}
                  hasNext={rows.page < pages}
                  onPrevious={() => {
                    goToPage(rows.page - 1);
                  }}
                  onNext={() => {
                    goToPage(rows.page + 1);
                  }}
                />
              ) : null}
            </>
          )}
        </div>
      </div>

      {dragging ? (
        <div
          data-testid="asset-dropzone"
          className="absolute inset-0 z-20 flex items-center justify-center rounded-lg border-2 border-dashed border-accent bg-surface/90 text-lg font-medium text-text"
          onDragOver={(event) => {
            event.preventDefault();
          }}
          onDragLeave={() => {
            setDragging(false);
          }}
          onDrop={(event) => {
            event.preventDefault();
            setDragging(false);
            addFiles([...event.dataTransfer.files]);
          }}
        >
          {t("assets.drop", { folder: folderLabel(folder ?? "") })}
        </div>
      ) : null}

      <UploadsPanel queue={queue} rows={uploads} floating />

      <NewFolderDialog
        open={dialog === "folder"}
        parent={folder ?? ""}
        onClose={() => {
          setDialog(null);
        }}
        onCreated={(path) => {
          setDialog(null);
          openFolder(path);
        }}
      />
      {dialog === "move" ? (
        <MoveAssetsDialog
          open
          assets={selectedAssets}
          folders={folders}
          onClose={() => {
            setDialog(null);
          }}
          onMoved={() => {
            setDialog(null);
            setSelected(new Set());
          }}
        />
      ) : null}
      {dialog === "trash" ? (
        <BulkTrashAssetsDialog
          open
          assets={selectedAssets}
          onClose={() => {
            setDialog(null);
          }}
          onDone={() => {
            setDialog(null);
            setSelected(new Set());
          }}
        />
      ) : null}
    </section>
  );
}

import { ListEmptyDrawing } from "../ui/drawings/ListEmptyDrawing";
import { EmptyState } from "../ui/EmptyState";
import { ActionBar, ScreenToolbar } from "../app/ActionBar";
import { ArrowDown, ArrowUp, ArrowUpDown, Plus } from "lucide-react";
import { useContext, useEffect, useMemo, useRef, useState } from "react";
import { mayInPanel } from "../app/access";
import { addPlace, createUrl as createUrlAt } from "../app/addPlace";
import { useAdminRouter } from "../app/adminRouter";
import {
  BulkPublishDialog,
  BulkTrashDialog,
  BulkUnpublishDialog,
  type BulkRow,
} from "../app/BulkDialogs";
import { useCurrentSite } from "../app/currentSite";
import { rememberPanelQuery, searchOf } from "../app/panelQuery";
import { ScreenHeading } from "../app/ScreenHeading";
import type { ViewProps } from "../app/views";
import { DataContext } from "../data/context";
import {
  contentTypeOf,
  fieldOf,
  panelOf,
  useSchema,
  type ContentTypeDescription,
  type FieldDescription,
} from "../data/schema";
import { useSession } from "../data/session";
import { formatDate, formatDateTime, formatNumber } from "../i18n/format";
import { pickLabel, t, useLanguage, type Language } from "../i18n";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import { Button } from "../ui/Button";
import { Checkbox } from "../ui/Checkbox";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import { Pagination } from "../ui/Pagination";
import { SearchInput } from "../ui/SearchInput";
import { Select, type SelectOption } from "../ui/Select";
import { StatusBadge, type Status } from "../ui/StatusBadge";
import { Table, Td, Th } from "../ui/Table";

/** One row of `leaf_list`. */
interface ListRow {
  leaf: string;
  title: string;
  content_type: string;
  status: Status;
  publish_at: string | null;
  unpublish_at: string | null;
  columns: Readonly<Record<string, unknown>>;
}

interface Page<T> {
  items: readonly T[];
  total: number;
  page: number;
  per_page: number;
}

interface PickerRow {
  leaf: string;
  title: string;
}

const STATUSES: readonly Status[] = ["draft", "published", "changed", "scheduled", "disabled"];
const NO_ROWS: Page<ListRow> = { items: [], total: 0, page: 1, per_page: 20 };
const NO_OPTIONS: Readonly<Record<string, Page<PickerRow> | undefined>> = {};
const NO_COLUMNS: readonly string[] = [];
const NO_SELECTION: ReadonlySet<string> = new Set();

/** A value as text, when it is a string or a number. */
function plain(value: unknown): string {
  return typeof value === "string" || typeof value === "number" ? String(value) : "";
}
const ALL = "all";
/** The query parameters of a list that are not filters. */
const OWN_QUERY: ReadonlySet<string> = new Set(["q", "status", "sort", "page"]);
/** The field types a sort key may have. */
const SORTABLE_TYPES: ReadonlySet<string> = new Set([
  "text",
  "number",
  "boolean",
  "date-time",
  "email",
  "select",
  "relation",
]);

function isSortable(column: string, type: ContentTypeDescription | null): boolean {
  if (column === "title") return true;
  if (column === "status") return false;
  const field = fieldOf(type, column);
  if (field === null || !field.indexed || !SORTABLE_TYPES.has(field.type)) return false;
  return field.type !== "relation" || field.options["multiple"] !== true;
}

function isFilter(field: FieldDescription | null): field is FieldDescription {
  if (field === null || !field.indexed) return false;
  return (
    field.type === "select" || (field.type === "relation" && field.options["multiple"] !== true)
  );
}

interface OptionDef {
  value: string;
  label: Readonly<{ en: string } & Partial<Record<string, string>>>;
}

/** A column value as the list shows it. */
function cellText(
  field: FieldDescription | null,
  value: unknown,
  relationTitles: ReadonlyMap<string, string>,
  language: Language,
): string {
  if (value === null || value === undefined || field === null) return "";
  switch (field.type) {
    case "date-time":
      return typeof value === "string"
        ? field.options["precision"] === "date"
          ? formatDate(value)
          : formatDateTime(value)
        : "";
    case "number":
      return typeof value === "number" ? formatNumber(value) : "";
    case "boolean":
      return value === true ? t("common.yes") : t("common.no");
    case "select": {
      const option = (field.options["options"] as readonly OptionDef[] | undefined)?.find(
        (candidate) => candidate.value === value,
      );
      return option === undefined ? plain(value) : pickLabel(option.label, language);
    }
    case "multi-select": {
      const options = (field.options["options"] as readonly OptionDef[] | undefined) ?? [];
      return Array.isArray(value)
        ? value
            .map((item) => {
              const option = options.find((candidate) => candidate.value === item);
              return option === undefined ? plain(item) : pickLabel(option.label, language);
            })
            .join(", ")
        : "";
    }
    case "relation":
      return Array.isArray(value)
        ? value.map((id) => relationTitles.get(plain(id)) ?? "").join(", ")
        : (relationTitles.get(plain(value)) ?? "");
    default:
      return plain(value);
  }
}

/** The view `panel.list`: one content type under one path, with search, filters and paging. */
export default function View({ props }: ViewProps) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const session = useSession();
  const language = useLanguage();
  const place = useCurrentSite();
  const data = useContext(DataContext);
  const site = screen.params["site"] ?? "";
  const handle = screen.params["panel"] ?? "";
  const query = screen.query;
  const panel =
    schema === null || place === null ? null : panelOf(schema, place.group.handle, handle);
  const type = schema === null ? null : contentTypeOf(schema, panel?.content_type);
  const rows = useMemo(() => (props["rows"] ?? NO_ROWS) as Page<ListRow>, [props]);
  const parent = addPlace(props["parent"]);
  const filterOptions = useMemo(
    () =>
      (props["filter_options"] ?? NO_OPTIONS) as Readonly<
        Record<string, Page<PickerRow> | undefined>
      >,
    [props],
  );
  const panelName = panel === null ? "" : pickLabel(panel.label, language);
  const typeLabel = type === null ? "" : pickLabel(type.label, language);
  const pluralLabel = type === null ? "" : pickLabel(type.label_plural, language);

  useEffect(() => {
    rememberPanelQuery(site, handle, searchOf(query));
  }, [site, handle, query]);

  // Titles of the leaves relation columns point at: from the filter options, and read for the rest.
  const [extraTitles, setExtraTitles] = useState<ReadonlyMap<string, string>>(new Map());
  const relationTitles = useMemo(() => {
    const titles = new Map<string, string>(extraTitles);
    for (const page of Object.values(filterOptions)) {
      for (const row of page?.items ?? []) titles.set(row.leaf, row.title);
    }
    return titles;
  }, [filterOptions, extraTitles]);
  const columns = panel?.columns ?? NO_COLUMNS;
  useEffect(() => {
    const missing = new Set<string>();
    for (const column of columns) {
      const field = fieldOf(type, column);
      if (field?.type !== "relation") continue;
      for (const row of rows.items) {
        const value = row.columns[column];
        for (const id of Array.isArray(value) ? value : [value]) {
          if (typeof id === "string" && !relationTitles.has(id)) missing.add(id);
        }
      }
    }
    if (missing.size === 0 || data === null) return undefined;
    let active = true;
    data
      .read("ref_summaries", { site, leaves: [...missing].slice(0, 200), assets: [] })
      .then((refs) => {
        if (!active) return;
        const titles = new Map(extraTitles);
        for (const id of missing) {
          const summary = refs.leaves[id] as { title?: string } | null | undefined;
          titles.set(id, summary?.title ?? t("relation.missing"));
        }
        setExtraTitles(titles);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [rows, columns, type, relationTitles, data, site, extraTitles]);

  // The selection is of the rows it was made on: a new page, another filter or a reload clears it.
  const [selection, setSelection] = useState<{ rows: Page<ListRow>; ids: ReadonlySet<string> }>({
    rows,
    ids: NO_SELECTION,
  });
  const selected = selection.rows === rows ? selection.ids : NO_SELECTION;
  const setSelected = (ids: ReadonlySet<string>) => {
    setSelection({ rows, ids });
  };
  const [dialog, setDialog] = useState<{
    kind: "publish" | "unpublish" | "trash";
    rows: readonly BulkRow[];
  } | null>(null);

  const navigate = (next: Record<string, string>) => {
    void router.navigate(`/admin/sites/${site}/panels/${handle}${searchOf(next)}`, {
      replace: true,
    });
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

  const filterFields = columns.map((column) => fieldOf(type, column)).filter(isFilter);
  const filtered =
    (query["q"] ?? "") !== "" ||
    (query["status"] ?? "") !== "" ||
    Object.entries(query).some(([name, value]) => !OWN_QUERY.has(name) && value !== "");
  const clearFilters = () => {
    const next: Record<string, string> = {};
    if (query["sort"] !== undefined && query["sort"] !== "") next["sort"] = query["sort"];
    sent.current = "";
    setText("");
    navigate(next);
  };

  const sort =
    query["sort"] !== undefined && query["sort"] !== "" ? query["sort"] : (panel?.sort ?? "title");
  const sortKey = sort.replace(/^-/, "");
  const descending = sort.startsWith("-");
  const toggleSort = (column: string) => {
    const next: Record<string, string> = {
      ...query,
      sort: sortKey === column && !descending ? `-${column}` : column,
    };
    delete next["page"];
    navigate(next);
  };

  const mayCreate = parent !== null && mayInPanel(session, site, handle, "edit");
  const mayPublish = mayInPanel(session, site, handle, "publish");
  const mayDelete = mayInPanel(session, site, handle, "delete");
  const createUrl = parent === null ? "" : createUrlAt(site, panel?.content_type ?? "", parent);
  const addLabel = t("list.add", { type: typeLabel });
  const addButton = (
    <Button
      variant="primary"
      onClick={() => {
        void router.navigate(createUrl);
      }}
    >
      <Icon icon={Plus} name="plus" />
      {addLabel}
    </Button>
  );

  const empty = rows.total === 0 && !filtered;
  const pages = Math.max(1, Math.ceil(rows.total / Math.max(1, rows.per_page)));
  const from = rows.total === 0 ? 0 : (rows.page - 1) * rows.per_page + 1;
  const to = from === 0 ? 0 : from + rows.items.length - 1;
  const goToPage = (page: number) => {
    const next = { ...query };
    if (page <= 1) delete next["page"];
    else next["page"] = String(page);
    navigate(next);
  };
  // A page past the last one (a stale `?page=` link, or a bulk delete that emptied the last page)
  // has no rows to show: the list goes to its last page in place.
  const pastEnd = rows.items.length === 0 && rows.total > 0 && rows.page > pages;
  useEffect(() => {
    if (!pastEnd) return;
    const next = { ...query };
    if (pages <= 1) delete next["page"];
    else next["page"] = String(pages);
    void router.navigate(`/admin/sites/${site}/panels/${handle}${searchOf(next)}`, {
      replace: true,
    });
  }, [pastEnd, pages, query, router, site, handle]);

  const allSelected = rows.items.length > 0 && rows.items.every((row) => selected.has(row.leaf));
  const someSelected = rows.items.some((row) => selected.has(row.leaf));
  const selectedRows: BulkRow[] = rows.items
    .filter((row) => selected.has(row.leaf))
    .map((row) => ({ leaf: row.leaf, title: row.title, content_type: row.content_type }));
  const statusOptions: SelectOption<string>[] = [
    { value: ALL, label: t("list.allStatuses") },
    ...STATUSES.map((status) => ({ value: status, label: t(`status.${status}`) })),
  ];
  const siteName = place?.site.name ?? site;
  const groupName = place?.group.name ?? "";

  const header = (column: string): string => {
    if (column === "status") return t("list.status");
    const field = fieldOf(type, column === "title" ? (type?.title ?? "title") : column);
    return field === null ? column : pickLabel(field.label, language);
  };

  return (
    <section className="flex flex-col gap-4">
      <ActionBar className="justify-between">
        <ScreenHeading title={panelName} />
        {mayCreate && !empty ? addButton : null}
      </ActionBar>

      {empty ? (
        <EmptyState
          drawing={<ListEmptyDrawing />}
          heading={
            <h2 className="text-xl font-semibold text-text">
              {t("list.empty", { plural: pluralLabel })}
            </h2>
          }
        >
          {mayCreate ? addButton : null}
        </EmptyState>
      ) : (
        <>
          <ScreenToolbar>
            <SearchInput
              label={t("list.search", { panel: panelName })}
              value={text}
              onChange={(event) => {
                onSearch(event.target.value);
              }}
            />
            <Select
              hideLabel
              label={t("list.status")}
              value={
                query["status"] !== undefined && query["status"] !== "" ? query["status"] : ALL
              }
              options={statusOptions}
              onValueChange={(value) => {
                setFilter("status", value === ALL ? null : value);
              }}
            />
            {filterFields.map((field) => {
              let options: SelectOption<string>[];
              let allLabel: string;
              if (field.type === "relation") {
                const target =
                  schema === null
                    ? null
                    : contentTypeOf(
                        schema,
                        (field.options["to"] as readonly string[] | undefined)?.[0],
                      );
                allLabel = t("list.filterAll", {
                  plural:
                    target === null
                      ? pickLabel(field.label, language)
                      : pickLabel(target.label_plural, language),
                });
                options = (filterOptions[field.handle]?.items ?? []).map((row) => ({
                  value: row.leaf,
                  label: row.title === "" ? t("common.untitled") : row.title,
                }));
              } else {
                allLabel = t("list.filterAllOptions");
                options = (
                  (field.options["options"] as readonly OptionDef[] | undefined) ?? []
                ).map((option) => ({
                  value: option.value,
                  label: pickLabel(option.label, language),
                }));
              }
              const value = query[field.handle];
              return (
                <Select
                  hideLabel
                  key={field.handle}
                  label={pickLabel(field.label, language)}
                  value={value !== undefined && value !== "" ? value : ALL}
                  options={[{ value: ALL, label: allLabel }, ...options]}
                  onValueChange={(next) => {
                    setFilter(field.handle, next === ALL ? null : next);
                  }}
                />
              );
            })}
            {filtered && rows.total > 0 ? (
              <Button onClick={clearFilters}>{t("list.clearFilters")}</Button>
            ) : null}
          </ScreenToolbar>

          <div role="status" className="sr-only">
            {selected.size > 0 ? t("list.selected", { n: selected.size }) : ""}
          </div>

          {pastEnd ? (
            <div aria-busy="true" className="flex flex-col gap-3" />
          ) : rows.total === 0 ? (
            <div className="flex flex-col items-start gap-3 py-8">
              <p className="text-base text-text">
                {t("list.filteredEmpty", { plural: pluralLabel })}
              </p>
              <Button onClick={clearFilters}>{t("list.clearFilters")}</Button>
            </div>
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
                  {mayPublish ? (
                    <>
                      <Button
                        onClick={() => {
                          setDialog({ kind: "publish", rows: selectedRows });
                        }}
                      >
                        {t("leaf.publish")}
                      </Button>
                      <Button
                        onClick={() => {
                          setDialog({ kind: "unpublish", rows: selectedRows });
                        }}
                      >
                        {t("leaf.unpublish")}
                      </Button>
                    </>
                  ) : null}
                  {mayDelete ? (
                    <Button
                      onClick={() => {
                        setDialog({ kind: "trash", rows: selectedRows });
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
              <Table caption={panelName}>
                <thead>
                  <tr>
                    <Th className="w-10">
                      <Checkbox
                        label={t("list.selectAll")}
                        checked={allSelected}
                        indeterminate={someSelected && !allSelected}
                        onCheckedChange={(checked) => {
                          setSelected(
                            checked ? new Set(rows.items.map((row) => row.leaf)) : new Set(),
                          );
                        }}
                      />
                    </Th>
                    {columns.map((column) => {
                      const label = header(column);
                      if (!isSortable(column, type)) return <Th key={column}>{label}</Th>;
                      const active = sortKey === column;
                      return (
                        <Th
                          key={column}
                          aria-sort={active ? (descending ? "descending" : "ascending") : "none"}
                        >
                          <button
                            type="button"
                            onClick={() => {
                              toggleSort(column);
                            }}
                            className="inline-flex items-center gap-1 rounded-sm text-sm font-medium text-muted hover:text-text"
                          >
                            {label}
                            <Icon
                              icon={active ? (descending ? ArrowDown : ArrowUp) : ArrowUpDown}
                              name="sort"
                            />
                          </button>
                        </Th>
                      );
                    })}
                  </tr>
                </thead>
                <tbody>
                  {rows.items.map((row) => {
                    const title = row.title === "" ? t("common.untitled") : row.title;
                    return (
                      <tr key={row.leaf}>
                        <Td>
                          <Checkbox
                            label={t("list.selectRow", { title })}
                            checked={selected.has(row.leaf)}
                            onCheckedChange={(checked) => {
                              const next = new Set(selected);
                              if (checked) next.add(row.leaf);
                              else next.delete(row.leaf);
                              setSelected(next);
                            }}
                          />
                        </Td>
                        {columns.map((column) => {
                          if (column === "title") {
                            return (
                              <Td key={column}>
                                <Link
                                  to={`/admin/sites/${site}/leaves/${row.leaf}`}
                                  className={row.status === "disabled" ? "text-muted" : "text-text"}
                                >
                                  {title}
                                </Link>
                              </Td>
                            );
                          }
                          if (column === "status") {
                            return (
                              <Td key={column}>
                                <span className="inline-flex flex-wrap items-center gap-1">
                                  <StatusBadge status={row.status} />
                                  {row.status === "scheduled" && row.publish_at !== null ? (
                                    <span className="text-xs text-muted">
                                      · {formatDateTime(row.publish_at)}
                                    </span>
                                  ) : null}
                                </span>
                                {row.unpublish_at !== null ? (
                                  <span className="block text-xs text-muted">
                                    {t("status.unpublishes", {
                                      date: formatDateTime(row.unpublish_at),
                                    })}
                                  </span>
                                ) : null}
                              </Td>
                            );
                          }
                          return (
                            <Td key={column} className="text-text">
                              {cellText(
                                fieldOf(type, column),
                                row.columns[column],
                                relationTitles,
                                language,
                              )}
                            </Td>
                          );
                        })}
                      </tr>
                    );
                  })}
                </tbody>
              </Table>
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
            </>
          )}
        </>
      )}

      {dialog?.kind === "publish" ? (
        <BulkPublishDialog
          open
          onClose={() => {
            setDialog(null);
          }}
          rows={dialog.rows}
          site={site}
          siteName={siteName}
        />
      ) : null}
      {dialog?.kind === "unpublish" ? (
        <BulkUnpublishDialog
          open
          onClose={() => {
            setDialog(null);
          }}
          rows={dialog.rows}
          site={site}
          siteName={siteName}
        />
      ) : null}
      {dialog?.kind === "trash" ? (
        <BulkTrashDialog
          open
          onClose={() => {
            setDialog(null);
          }}
          rows={dialog.rows}
          groupName={groupName}
        />
      ) : null}
    </section>
  );
}

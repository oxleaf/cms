import { ListEmptyDrawing } from "../ui/drawings/ListEmptyDrawing";
import { EmptyState } from "../ui/EmptyState";
import { ActionBar, ScreenToolbar } from "../app/ActionBar";
import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  EyeOff,
  Plus,
  SlidersHorizontal,
  Trash2,
  X,
  type LucideIcon,
} from "lucide-react";
import { clsx } from "clsx";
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
import { ListFilterSheet, type ListFilter, type SortKind } from "../app/ListFilterSheet";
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
import { RAIL, useMediaQuery } from "../lib/media";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../lib/timing";
import { Button, buttonClass, IconButton } from "../ui/Button";
import { Checkbox } from "../ui/Checkbox";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import { Menu, type MenuItem } from "../ui/Menu";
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

/** How the directions of a sort on this column read. */
function sortKind(column: string, type: ContentTypeDescription | null): SortKind {
  const field = column === "title" ? null : fieldOf(type, column);
  if (field === null || field.type === "text" || field.type === "email") return "text";
  return field.type === "date-time" ? "date" : "other";
}

/**
 * The cells of a row on a phone: the checkbox, then the title above the status and the first other
 * column. The rest of the columns show from 768 px.
 */
const PHONE_CELL = "max-md:block max-md:h-auto max-md:border-0 max-md:p-0";
const PHONE_ROW =
  "max-md:relative max-md:grid max-md:min-h-[70px] max-md:grid-cols-[2.25rem_auto_minmax(0,1fr)_1.5rem] max-md:content-center max-md:items-center max-md:gap-y-[5px] max-md:border-b max-md:border-border-default max-md:px-1 max-md:py-2.5";

/** The view `panel.list`: one content type under one path, with search, filters and paging. */
export default function View({ props }: ViewProps) {
  const router = useAdminRouter();
  const screen = router.useScreen();
  const schema = useSchema();
  const session = useSession();
  const language = useLanguage();
  const place = useCurrentSite();
  const data = useContext(DataContext);
  const phone = !useMediaQuery(RAIL);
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
  const [filtering, setFiltering] = useState(false);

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
  const rangeText = t("list.range", { from, to, total: rows.total });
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
  const listFilters: ListFilter[] = [
    {
      name: "status",
      label: t("list.status"),
      value: query["status"] !== undefined && query["status"] !== "" ? query["status"] : ALL,
      options: [
        { value: ALL, label: t("list.allStatuses") },
        ...STATUSES.map((status) => ({ value: status, label: t(`status.${status}`) })),
      ],
    },
    ...filterFields.map((field): ListFilter => {
      let options: SelectOption<string>[];
      let allLabel: string;
      if (field.type === "relation") {
        const target =
          schema === null
            ? null
            : contentTypeOf(schema, (field.options["to"] as readonly string[] | undefined)?.[0]);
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
        options = ((field.options["options"] as readonly OptionDef[] | undefined) ?? []).map(
          (option) => ({ value: option.value, label: pickLabel(option.label, language) }),
        );
      }
      const value = query[field.handle];
      return {
        name: field.handle,
        label: pickLabel(field.label, language),
        value: value !== undefined && value !== "" ? value : ALL,
        options: [{ value: ALL, label: allLabel }, ...options],
      };
    }),
  ];
  const activeFilters = listFilters.filter((filter) => filter.value !== ALL).length;
  const selectAll = () => {
    setSelected(new Set(rows.items.map((row) => row.leaf)));
  };
  const openDialog = (kind: "publish" | "unpublish" | "trash") => () => {
    setDialog({ kind, rows: selectedRows });
  };
  const bulkActions: (MenuItem & { icon: LucideIcon })[] = [
    ...(mayPublish
      ? [
          { label: t("leaf.publish"), icon: Check, onSelect: openDialog("publish") },
          { label: t("leaf.unpublish"), icon: EyeOff, onSelect: openDialog("unpublish") },
        ]
      : []),
    ...(mayDelete
      ? [{ label: t("leaf.delete"), icon: Trash2, onSelect: openDialog("trash"), danger: true }]
      : []),
  ];
  // What a phone shows beside the status: the panel's first other column.
  const second = columns.find((column) => column !== "title" && column !== "status");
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
          <ScreenToolbar className="border-b-0! max-md:flex-nowrap">
            <SearchInput
              wide={phone}
              label={t("list.search", { panel: panelName })}
              value={text}
              onChange={(event) => {
                onSearch(event.target.value);
              }}
            />
            {phone ? (
              <IconButton
                variant="secondary"
                label={
                  activeFilters === 0
                    ? t("list.filterAndSort")
                    : t("list.filterAndSortActive", { n: activeFilters })
                }
                className="relative"
                onClick={() => {
                  setFiltering(true);
                }}
              >
                <Icon icon={SlidersHorizontal} name="sliders-horizontal" />
                {activeFilters === 0 ? null : (
                  <span
                    aria-hidden="true"
                    className="absolute -top-1 -right-1 size-3 rounded-full border-2 border-surface bg-accent"
                  />
                )}
              </IconButton>
            ) : (
              listFilters.map((filter) => (
                <Select
                  hideLabel
                  key={filter.name}
                  label={filter.label}
                  value={filter.value}
                  options={filter.options}
                  onValueChange={(value) => {
                    setFilter(filter.name, value === ALL ? null : value);
                  }}
                />
              ))
            )}
            {!phone && filtered && rows.total > 0 ? (
              <Button variant="ghost" onClick={clearFilters}>
                {t("list.clearFilters")}
              </Button>
            ) : null}
            {phone || rows.items.length === 0 ? null : (
              <span className="ml-auto text-sm text-muted">{rangeText}</span>
            )}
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
              {selected.size > 0 ? (
                <div
                  role="toolbar"
                  aria-label={t("list.bulkActions")}
                  className="-mt-4 mb-3 flex min-h-12 items-center gap-1.5 rounded-md bg-accent-subtle pr-1.5 pl-4 max-md:min-h-13"
                >
                  <span className="text-base font-medium text-accent md:mr-2 md:border-r md:border-border-raised md:pr-3.5">
                    {t("list.selected", { n: selected.size })}
                  </span>
                  {bulkActions.length === 0 ? null : phone ? (
                    <Menu
                      label={t("list.actions")}
                      sheetTitle={t("list.selected", { n: selected.size })}
                      triggerClassName={buttonClass("secondary", "ml-auto")}
                      trigger={
                        <>
                          {t("list.actions")}
                          <Icon icon={ChevronDown} name="chevron-down" />
                        </>
                      }
                      items={[
                        // The header's checkbox does not show on a phone.
                        ...(allSelected
                          ? []
                          : [{ label: t("list.selectAll"), onSelect: selectAll }]),
                        ...bulkActions,
                      ]}
                    />
                  ) : (
                    bulkActions.map((action) => (
                      <Button
                        key={action.label}
                        variant="ghost"
                        className={action.danger === true ? "text-danger!" : undefined}
                        onClick={action.onSelect}
                      >
                        <Icon icon={action.icon} name="action" />
                        {action.label}
                      </Button>
                    ))
                  )}
                  <IconButton
                    label={t("list.clearSelection")}
                    className={phone && bulkActions.length > 0 ? undefined : "ml-auto"}
                    onClick={() => {
                      setSelected(new Set());
                    }}
                  >
                    <Icon icon={X} name="x" />
                  </IconButton>
                </div>
              ) : null}
              <Table caption={panelName} layout="list">
                <thead className="max-md:hidden">
                  <tr>
                    <Th className="w-10">
                      <Checkbox
                        label={t("list.selectAll")}
                        checked={allSelected}
                        indeterminate={someSelected && !allSelected}
                        onCheckedChange={(checked) => {
                          if (checked) selectAll();
                          else setSelected(new Set());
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
                            className="inline-flex items-center gap-[5px] rounded-sm text-sm font-medium text-body hover:text-text [&>svg]:size-3.5"
                          >
                            {label}
                            <Icon
                              icon={active ? (descending ? ArrowDown : ArrowUp) : ChevronsUpDown}
                              name="sort"
                            />
                          </button>
                        </Th>
                      );
                    })}
                  </tr>
                </thead>
                <tbody role="rowgroup" className="max-md:block">
                  {rows.items.map((row) => {
                    const title = row.title === "" ? t("common.untitled") : row.title;
                    return (
                      <tr
                        key={row.leaf}
                        role="row"
                        className={clsx(PHONE_ROW, selected.has(row.leaf) && "bg-accent-subtle")}
                      >
                        <Td
                          role="cell"
                          className={clsx(
                            PHONE_CELL,
                            // Above the title's link, with a target of 45 px.
                            "max-md:z-10 max-md:row-span-2 max-md:[&>*]:relative max-md:[&>*]:after:absolute max-md:[&>*]:after:-inset-3.5",
                          )}
                        >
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
                              <Td
                                key={column}
                                role="cell"
                                className={clsx(
                                  PHONE_CELL,
                                  "max-md:col-span-2 max-md:col-start-2 max-md:row-start-1",
                                )}
                              >
                                {/* On a phone the link covers the row, which a chevron ends. */}
                                <Link
                                  to={`/admin/sites/${site}/leaves/${row.leaf}`}
                                  className={clsx(
                                    "font-medium max-md:block max-md:truncate max-md:text-md max-md:after:absolute max-md:after:inset-0",
                                    row.status === "disabled" ? "text-muted!" : "text-text",
                                  )}
                                >
                                  {title}
                                </Link>
                                <span className="absolute top-1/2 right-1 -translate-y-1/2 text-muted md:hidden">
                                  <Icon icon={ChevronRight} name="chevron-right" />
                                </span>
                              </Td>
                            );
                          }
                          if (column === "status") {
                            return (
                              <Td
                                key={column}
                                role="cell"
                                // On a phone the badge and the line below it are cells of the grid.
                                className="max-md:contents"
                              >
                                <span className="flex max-md:col-start-2 max-md:row-start-2 max-md:pr-2">
                                  <StatusBadge status={row.status} scheduledFor={row.publish_at} />
                                </span>
                                {row.unpublish_at !== null ? (
                                  <span className="block text-xs text-muted max-md:col-span-2 max-md:col-start-2 max-md:row-start-3">
                                    {t("status.unpublishes", {
                                      date: formatDateTime(row.unpublish_at),
                                    })}
                                  </span>
                                ) : null}
                              </Td>
                            );
                          }
                          return (
                            <Td
                              key={column}
                              role="cell"
                              className={clsx(
                                "text-body",
                                column === second
                                  ? [
                                      PHONE_CELL,
                                      "max-md:col-start-3 max-md:row-start-2 max-md:truncate max-md:text-sm max-md:text-muted",
                                    ]
                                  : "max-md:hidden",
                              )}
                            >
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
                rangeText={phone ? rangeText : undefined}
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

      {phone && filtering ? (
        <ListFilterSheet
          filters={listFilters}
          columns={columns
            .filter((column) => isSortable(column, type))
            .map((column) => ({
              value: column,
              label: header(column),
              kind: sortKind(column, type),
            }))}
          sort={{ column: sortKey, descending }}
          onClose={() => {
            setFiltering(false);
          }}
          {...(filtered
            ? {
                onClear: () => {
                  setFiltering(false);
                  clearFilters();
                },
              }
            : {})}
          onApply={(values, order) => {
            setFiltering(false);
            const next: Record<string, string> = { ...query };
            for (const [name, value] of Object.entries(values)) {
              next[name] = value === ALL ? "" : value;
            }
            if (order.column !== sortKey || order.descending !== descending) {
              next["sort"] = `${order.descending ? "-" : ""}${order.column}`;
            }
            // An empty filter and the page leave the query, as with one filter at a time.
            navigate(
              Object.fromEntries(
                Object.entries(next).filter(
                  ([name, value]) => name !== "page" && (!(name in values) || value !== ""),
                ),
              ),
            );
          }}
        />
      ) : null}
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

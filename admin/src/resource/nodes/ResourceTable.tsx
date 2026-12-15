// The table of an index view or a related section: search, filters, sort, paging, the empty and
// filtered-empty states, the header controls and the row controls. Query state is the URL's on an
// index; a navigation with `replace` changes it.

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { readFailure } from "../../app/actions";
import { ReadFailureAlert } from "../../app/ReadFailureAlert";
import { useData } from "../../data/context";
import { useSchema } from "../../data/schema";
import { useSession } from "../../data/session";
import { t } from "../../i18n";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../../lib/timing";
import { Button } from "../../ui/Button";
import { Combobox, type ComboboxOption } from "../../ui/Combobox";
import { Pagination } from "../../ui/Pagination";
import { RadioGroup } from "../../ui/RadioGroup";
import { SearchInput } from "../../ui/SearchInput";
import { Select } from "../../ui/Select";
import { Table, Td, Th } from "../../ui/Table";
import { useDescription, useTimeZone } from "../context";
import { optionItems } from "../fields";
import { memberAt, resolveInput, str, type RefScope } from "../refs";
import { holdsPermission, textOf } from "../texts";
import type { FilterJson, ResourceJson, Rows, TableJson } from "../types";
import { CellValue, UnsupportedNode, fillTemplate } from "./Cell";
import { adminPath, ControlHost, RowControls } from "./Controls";

const FILTER_KINDS = new Set(["select", "radio", "combobox", "date_from", "date_to"]);

/** A header cell for assistive technology only: one pixel, clipped, still in the table's tree. */
const HIDDEN_CELL: CSSProperties = {
  position: "absolute",
  width: "1px",
  height: "1px",
  padding: 0,
  margin: "-1px",
  overflow: "hidden",
  clipPath: "inset(50%)",
  whiteSpace: "nowrap",
  border: 0,
};

/** The offset of a time zone from UTC at an instant, in minutes. */
function offsetMinutes(zone: string, at: number): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: zone,
    hourCycle: "h23",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  }).formatToParts(new Date(at));
  const part = (type: string) => Number(parts.find((entry) => entry.type === type)?.value ?? 0);
  const local = Date.UTC(
    part("year"),
    part("month") - 1,
    part("day"),
    part("hour"),
    part("minute"),
    part("second"),
  );
  return Math.round((local - at) / 60000);
}

function zoneOf(zone: string | undefined): string {
  return zone ?? Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/** The instant a day starts in a time zone, as RFC 3339; `days` moves the day. */
export function startOfDay(date: string, zone: string | undefined, days = 0): string | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (match === null) return null;
  const [, y = "0", m = "1", d = "1"] = match;
  const guess = Date.UTC(Number(y), Number(m) - 1, Number(d) + days);
  const name = zoneOf(zone);
  let instant = guess - offsetMinutes(name, guess) * 60000;
  instant = guess - offsetMinutes(name, instant) * 60000;
  return new Date(instant).toISOString().replace(".000Z", "Z");
}

/** The date an instant falls on in a time zone; `days` moves the day. */
export function dayOf(instant: string, zone: string | undefined, days = 0): string {
  const at = new Date(instant).getTime();
  if (Number.isNaN(at)) return "";
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: zoneOf(zone),
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(new Date(at + days * 86_400_000));
}

/** The query without its page: a new search or filter starts at the first page. */
function withoutPage(query: Readonly<Record<string, string>>): Record<string, string> {
  return Object.fromEntries(Object.entries(query).filter(([key]) => key !== "page"));
}

/** The keys a table keeps in the query: `q`, `page`, `sort` and its filters. */
function filterKeys(table: TableJson): string[] {
  return table.filters.map((filter) => filter.key);
}

/** Whether the query holds a search or a filter. */
function filtered(table: TableJson, query: Readonly<Record<string, string>>): boolean {
  return (query["q"] ?? "") !== "" || filterKeys(table).some((key) => (query[key] ?? "") !== "");
}

function searchOf(query: Readonly<Record<string, string>>): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) if (value !== "") params.set(key, value);
  const text = params.toString();
  return text === "" ? "" : `?${text}`;
}

/** One filter's control. */
function FilterControl({
  filter,
  query,
  options,
  scope,
  onChange,
}: {
  filter: FilterJson;
  query: Readonly<Record<string, string>>;
  options: unknown;
  scope: RefScope;
  onChange: (value: string) => void;
}) {
  const data = useData();
  const session = useSession();
  const schema = useSchema();
  const description = useDescription();
  const zone = useTimeZone();
  const label = textOf(filter.label, scope);
  const value = query[filter.key] ?? "";
  const [found, setFound] = useState<unknown>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );
  const items = optionItems(filter.options, {
    scope,
    session,
    schema,
    loaded: found ?? options,
    auditCodes: description.labels.audit_codes,
  });
  switch (filter.kind) {
    case "radio":
    case "select": {
      const all =
        filter.options !== null && "site_groups" in filter.options
          ? t("trash.group.all")
          : t("list.filterAllOptions");
      const withAll = items[0]?.value === "" ? items : [{ value: "", label: all }, ...items];
      return filter.kind === "radio" ? (
        <RadioGroup label={label} value={value} options={withAll} onValueChange={onChange} />
      ) : (
        <Select label={label} value={value} options={withAll} onValueChange={onChange} />
      );
    }
    case "combobox": {
      const choices: ComboboxOption[] = items.map((item) => ({
        value: item.value,
        label: item.label,
      }));
      const read = filter.options !== null && "read" in filter.options ? filter.options.read : null;
      return (
        <Combobox
          label={label}
          options={choices}
          value={choices.find((option) => option.value === value) ?? null}
          onValueChange={(next) => {
            onChange(next?.value ?? "");
          }}
          {...(read === null
            ? {}
            : {
                onInputValueChange: (text: string) => {
                  if (timer.current !== null) clearTimeout(timer.current);
                  timer.current = setTimeout(() => {
                    timer.current = null;
                    void data
                      .readByName(read.name, { ...resolveInput(read.input, scope), q: text })
                      .then(setFound, () => undefined);
                  }, PICKER_SEARCH_DEBOUNCE_MS);
                },
              })}
        />
      );
    }
    case "date_from":
    case "date_to": {
      const shown = value === "" ? "" : dayOf(value, zone, filter.kind === "date_to" ? -1 : 0);
      return (
        <label className="flex flex-col gap-1">
          <span className="text-base font-medium">{label}</span>
          <input
            type="date"
            value={shown}
            className="h-8 rounded-md border border-border-strong bg-surface px-2.5"
            onChange={(event) => {
              const date = event.target.value;
              const instant =
                date === ""
                  ? ""
                  : (startOfDay(date, zone, filter.kind === "date_to" ? 1 : 0) ?? "");
              onChange(instant);
            }}
          />
        </label>
      );
    }
    default:
      return <UnsupportedNode />;
  }
}

/** The `index`th control of the body row with this record key. */
function rowControl(
  body: HTMLTableSectionElement | null,
  key: string | null,
  index: number,
): HTMLElement | null {
  if (body === null || key === null) return null;
  const row = Array.from(body.querySelectorAll<HTMLTableRowElement>("tr")).find(
    (candidate) => candidate.dataset["key"] === key,
  );
  return row?.querySelectorAll<HTMLElement>("[data-row-control], [id^='rowmenu-']")[index] ?? null;
}

export interface ResourceTableProps {
  table: TableJson;
  resource: ResourceJson;
  rows: Rows | null;
  scope: RefScope;
  /** The query of the table: the URL's on an index, the section's own on a related table. */
  query: Readonly<Record<string, string>>;
  /** A new query; `replace` navigations on an index. */
  onQuery: (next: Record<string, string>) => void;
  /** The filter options the loader read, by filter key. */
  options: unknown;
  /** Where focus goes when the last row was removed. */
  heading: () => HTMLElement | null;
  /** Prefixes the DOM ids of the rows' menus. */
  idBase: string;
  /** False when the screen shows the header controls itself, in its action bar. */
  headerControls?: boolean;
  /** Reads the rows again with the same query; the screen's reload by default. */
  reload?: () => void;
  /** The error of a read of the rows the table owner made itself, with its retry. */
  failure?: { error: unknown; retry: () => void } | null;
}

/** A table of a description. */
export function ResourceTable(props: ResourceTableProps) {
  const { table, resource, scope } = props;
  const schema = useSchema();
  const session = useSession();
  // The query this table navigated to, until the screen's query changes.
  const queryKey = JSON.stringify(props.query);
  const [local, setLocal] = useState<{ source: string; query: Record<string, string> } | null>(
    null,
  );
  const query: Record<string, string> =
    local !== null && local.source === queryKey ? local.query : { ...props.query };
  const [search, setSearch] = useState(query["q"] ?? "");
  const searchTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (searchTimer.current !== null) clearTimeout(searchTimer.current);
    },
    [],
  );
  // The rows removed after their control succeeded, until the screen's rows change.
  const rowsKey = JSON.stringify(
    props.rows?.items.map((row) => memberAt(row, resource.record_key)),
  );
  const [gone, setGone] = useState<{ source: string; keys: ReadonlySet<string> } | null>(null);
  const removed: ReadonlySet<string> =
    gone !== null && gone.source === rowsKey ? gone.keys : new Set();
  const bodyRef = useRef<HTMLTableSectionElement>(null);
  const textScope = { ...scope, resource, schema };

  const change = (next: Record<string, string>) => {
    const clean: Record<string, string> = {};
    for (const [key, value] of Object.entries(next)) if (value !== "") clean[key] = value;
    setLocal({ source: queryKey, query: clean });
    props.onQuery(clean);
  };
  const setFilter = (key: string, value: string) => {
    change(withoutPage({ ...query, [key]: value }));
  };
  const clear = () => {
    const dropped = ["q", "page", ...filterKeys(table)];
    setSearch("");
    change(Object.fromEntries(Object.entries(query).filter(([key]) => !dropped.includes(key))));
  };

  const rows = (props.rows?.items ?? []).filter(
    (row) => !removed.has(str(memberAt(row, resource.record_key))),
  );
  const isFiltered = filtered(table, query);
  // The column of row controls is there when the user may use one of them somewhere.
  const controlSite = resource.scope === "site" ? (scope.site ?? null) : null;
  const hasRowControls = table.row_controls.some(
    (control) =>
      control.needs.length === 0 ||
      control.needs.some((need) => holdsPermission(session, need, controlSite)),
  );
  const titleOf = (row: unknown): string => {
    if (resource.title !== null) {
      const value = memberAt(row, resource.title);
      if (value !== null) return str(value);
    }
    const first = table.columns[0];
    if (first === undefined) return "";
    const member =
      first.member === null ? fillTemplate(first.template ?? "", row) : memberAt(row, first.member);
    return str(member);
  };

  const total = props.rows?.total;
  const page = props.rows?.page ?? 1;
  const perPage = props.rows?.per_page ?? 0;
  const pages = total === undefined || perPage === 0 ? 1 : Math.max(1, Math.ceil(total / perPage));
  const goto = (next: number) => {
    change({ ...query, page: String(next) });
  };

  /**
   * After a row went: focus the same control in the next row, else the previous, else the heading;
   * then read the rows again with the same query, so the range, the total and the empty state
   * follow. A page whose last row went shows the page before it.
   */
  const removeRow = (key: string, index: number, controlIndex: number) => {
    const neighbours = [rows[index + 1], rows[index - 1]].map((row) =>
      row === undefined ? null : str(memberAt(row, resource.record_key)),
    );
    setGone({ source: rowsKey, keys: new Set([...removed, key]) });
    requestAnimationFrame(() => {
      // By key: the rows may have been read again meanwhile.
      const [next = null, previous = null] = neighbours;
      (
        rowControl(bodyRef.current, next, controlIndex) ??
        rowControl(bodyRef.current, previous, controlIndex) ??
        props.heading()
      )?.focus();
    });
    if (rows.length === 1 && page > 1) {
      goto(page - 1);
    } else if (props.reload !== undefined) {
      props.reload();
    }
    // On a screen of its own the table needs no read: the screen reloads after every action.
  };

  const sortState = (key: string): "ascending" | "descending" | undefined => {
    const current = query["sort"] ?? table.sort?.default ?? "";
    if (current === key) return "ascending";
    if (current === `-${key}`) return "descending";
    return undefined;
  };

  let content: ReactNode;
  if (props.failure !== undefined && props.failure !== null) {
    content = (
      <ReadFailureAlert failure={readFailure(props.failure.error)} onRetry={props.failure.retry} />
    );
  } else if (rows.length === 0 && !isFiltered) {
    content = table.empty === null ? null : <p>{textOf(table.empty, textScope)}</p>;
  } else if (rows.length === 0) {
    content = (
      <div className="flex flex-col items-start gap-2">
        <p>{table.filtered_empty === null ? "" : textOf(table.filtered_empty, textScope)}</p>
        <Button type="button" variant="secondary" onClick={clear}>
          {t("list.clearFilters")}
        </Button>
      </div>
    );
  } else {
    content = (
      <Table caption={textOf(table.caption, textScope)} rows="resource">
        <thead>
          <tr>
            {table.columns.map((column, index) => {
              const header = textOf(column.header, textScope);
              if (column.sort === null) return <Th key={index}>{header}</Th>;
              const sortKey = column.sort;
              const state = sortState(sortKey);
              return (
                <Th key={index} aria-sort={state}>
                  <button
                    type="button"
                    onClick={() => {
                      const next = {
                        ...query,
                        sort: state === "ascending" ? `-${sortKey}` : sortKey,
                      };
                      change(next);
                    }}
                  >
                    {header}
                  </button>
                </Th>
              );
            })}
            {hasRowControls ? (
              <th scope="col" style={HIDDEN_CELL}>
                {t("table.actions")}
              </th>
            ) : null}
          </tr>
        </thead>
        <tbody ref={bodyRef}>
          {rows.map((row, index) => {
            const key = str(memberAt(row, resource.record_key));
            const rowScope: RefScope = { ...scope, row };
            const detailPath =
              resource.paths.detail === null
                ? null
                : adminPath(resource.paths.detail, scope.site, key);
            const title = titleOf(row);
            return (
              <tr key={key} data-key={key}>
                {table.columns.map((column, columnIndex) => (
                  <Td key={columnIndex}>
                    <CellValue
                      column={column}
                      row={row}
                      scope={rowScope}
                      resource={resource}
                      detailPath={detailPath}
                    />
                  </Td>
                ))}
                {hasRowControls ? (
                  <Td>
                    <RowControls
                      controls={table.row_controls}
                      resource={resource}
                      scope={rowScope}
                      rowTitle={title}
                      menuId={`rowmenu-${props.idBase}-${String(index)}`}
                      source={
                        resource.detail === null
                          ? null
                          : {
                              read: resource.detail.read,
                              keyInput: resource.detail.key_input,
                              id: key,
                            }
                      }
                      handlers={{
                        onRemoveRow: () => {
                          removeRow(key, index, 0);
                        },
                      }}
                    />
                  </Td>
                ) : null}
              </tr>
            );
          })}
        </tbody>
      </Table>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {table.intro === null ? null : <p>{textOf(table.intro, textScope)}</p>}
      {props.headerControls === false || table.header_controls.length === 0 ? null : (
        <div className="flex gap-2">
          {table.header_controls.map((control, index) => (
            <ControlHost
              key={index}
              control={control}
              resource={resource}
              scope={scope}
              mode="button"
            />
          ))}
        </div>
      )}
      {table.search === null && table.filters.length === 0 ? null : (
        <div role="search" className="flex flex-wrap items-end gap-3">
          {table.search === null ? null : (
            <SearchInput
              label={textOf(table.search.label, textScope)}
              value={search}
              onChange={(event) => {
                const text = event.target.value;
                setSearch(text);
                if (searchTimer.current !== null) clearTimeout(searchTimer.current);
                searchTimer.current = setTimeout(() => {
                  searchTimer.current = null;
                  change(withoutPage({ ...query, q: text }));
                }, PICKER_SEARCH_DEBOUNCE_MS);
              }}
            />
          )}
          {table.filters.map((filter) =>
            FILTER_KINDS.has(filter.kind) ? (
              <FilterControl
                key={filter.key}
                filter={filter}
                query={query}
                options={memberAt(props.options, filter.key)}
                scope={textScope}
                onChange={(value) => {
                  setFilter(filter.key, value);
                }}
              />
            ) : (
              <UnsupportedNode key={filter.key} />
            ),
          )}
          {isFiltered && rows.length > 0 ? (
            <Button type="button" variant="ghost" onClick={clear}>
              {t("list.clearFilters")}
            </Button>
          ) : null}
        </div>
      )}
      {content}
      {(props.failure !== undefined && props.failure !== null) ||
      total === undefined ||
      pages <= 1 ? null : (
        <Pagination
          label={t("list.pagination")}
          previousLabel={t("list.previousPage")}
          nextLabel={t("list.nextPage")}
          pageText={t("list.range", {
            from: (page - 1) * perPage + 1,
            to: Math.min(total, page * perPage),
            total,
          })}
          hasPrevious={page > 1}
          hasNext={page < pages}
          onPrevious={() => {
            goto(page - 1);
          }}
          onNext={() => {
            goto(page + 1);
          }}
        />
      )}
    </div>
  );
}

/** The query of an index screen's URL: the screen's query with the index path. */
export function indexUrl(
  resource: ResourceJson,
  site: string | null | undefined,
  query: Readonly<Record<string, string>>,
): string {
  return `${adminPath(resource.paths.index, site)}${searchOf(query)}`;
}

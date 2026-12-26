// The relation picker: a dialog that lists every leaf of the allowed content types in the site's
// group, sorted by title, with search, a content type filter, paging, and "Create new".

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { afterReadFailure, readFailure } from "../../app/actions";
import { ReadFailureAlert } from "../../app/ReadFailureAlert";
import { useData } from "../../data/context";
import { contentTypeOf, useSchema, type ContentTypeDescription } from "../../data/schema";
import { useSessionStore } from "../../data/session";
import { pickLabel, t, useLanguage } from "../../i18n";
import { PICKER_SEARCH_DEBOUNCE_MS } from "../../lib/timing";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { SelectControl } from "../../ui/SelectControl";
import { StatusBadge } from "../../ui/StatusBadge";
import { INPUT } from "../fields/styles";
import { CreateSlideOver } from "./CreateSlideOver";
import { statusOf } from "./LeafRow";

/** A leaf as the picker lists it: one hit of `leaf_search` on the site. */
export interface PickedLeaf {
  leaf: string;
  title: string;
  content_type: string;
  path: string | null;
  status: string;
  [key: string]: unknown;
}

/** Where "Create new" creates a leaf: its content type, under `parent` (`null`: the data root). */
export interface CreateTarget {
  type: ContentTypeDescription;
  parent: string | null;
}

export interface RelationPickerProps {
  open: boolean;
  onClose: () => void;
  /** The dialog's name: "Choose {target type label}". */
  title: string;
  site: string;
  /** The content types the field allows. */
  contentTypes: readonly string[];
  multiple: boolean;
  /** The leaves the field holds: "Already added". */
  selected: readonly string[];
  /** The leaf being edited: "This item". */
  self: string | null;
  /** How many more leaves a multiple field takes; `null` without a maximum. */
  capacity: number | null;
  onPick: (rows: readonly PickedLeaf[]) => void;
  /** "Create new {type}", when the user may create one. */
  create?: CreateTarget | null;
  /** Where focus goes when the dialog closes. */
  finalFocus?: () => HTMLElement | null;
}

const PER_PAGE = 20;

/**
 * The picker dialog. Focus starts in "Search"; ArrowDown moves into the list, ArrowUp and
 * ArrowDown between options, Enter or Space selects; Escape closes. A single field takes the
 * activated leaf and closes; a multiple field toggles options and confirms with "Add {n}".
 */
export function RelationPicker(props: RelationPickerProps) {
  const searchRef = useRef<HTMLInputElement>(null);
  return (
    <Dialog
      open={props.open}
      onOpenChange={(next) => {
        if (!next) props.onClose();
      }}
      title={props.title}
      initialFocus={searchRef}
      {...(props.finalFocus === undefined ? {} : { finalFocus: props.finalFocus })}
      size="lg"
    >
      {props.open ? <PickerBody {...props} searchRef={searchRef} /> : null}
    </Dialog>
  );
}

interface Page {
  rows: PickedLeaf[];
  total: number;
  page: number;
}

function PickerBody({
  onClose,
  title,
  site,
  contentTypes,
  multiple,
  selected,
  self,
  capacity,
  onPick,
  create,
  searchRef,
}: RelationPickerProps & { searchRef: React.RefObject<HTMLInputElement | null> }) {
  const data = useData();
  const sessionStore = useSessionStore();
  const schema = useSchema();
  const language = useLanguage();
  const baseId = useId();
  const [query, setQuery] = useState("");
  const [type, setType] = useState("");
  const [page, setPage] = useState<Page | null>(null);
  const [chosen, setChosen] = useState<PickedLeaf[]>([]);
  const [notice, setNotice] = useState<string | null>(null);
  const [failed, setFailed] = useState<{ error: unknown; retry: () => void } | null>(null);
  const [creating, setCreating] = useState(false);
  const [active, setActive] = useState(0);
  const request = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const options = useRef(new Map<number, HTMLElement>());

  // An older answer never replaces a newer one: each load numbers its request.
  const load = async (q: string, filter: string, pageNumber: number, append: boolean) => {
    const mine = (request.current += 1);
    setFailed(null);
    try {
      const out = await data.read("leaf_search", {
        site,
        q,
        content_types: filter === "" ? [...contentTypes] : [filter],
        scope: "picker",
        sort: "title",
        page: pageNumber,
        per_page: PER_PAGE,
      });
      if (mine !== request.current) return;
      const rows = out.items as unknown as PickedLeaf[];
      setPage((previous) => ({
        rows: append && previous !== null ? [...previous.rows, ...rows] : rows,
        total: out.total,
        page: pageNumber,
      }));
      if (!append) setActive(0);
    } catch (error) {
      if (mine !== request.current) return;
      afterReadFailure(data, sessionStore, error);
      // Rows of another search do not answer this one; a failed "Show more" keeps its rows.
      if (!append) setPage(null);
      setFailed({
        error,
        retry: () => {
          void load(q, filter, pageNumber, append);
        },
      });
    }
  };

  // The first page loads once, when the picker opens.
  const first = useRef(load);
  useEffect(() => {
    void first.current("", "", 1, false);
    return () => {
      clearTimeout(timer.current);
    };
  }, []);

  const typeOptions =
    schema === null
      ? []
      : contentTypes
          .map((handle) => contentTypeOf(schema, handle))
          .filter((candidate): candidate is ContentTypeDescription => candidate !== null);

  const disabledReason = (row: PickedLeaf): string | null => {
    if (row.leaf === self) return t("relation.thisItem");
    if (selected.includes(row.leaf)) return t("relation.alreadyAdded");
    return null;
  };

  const activate = (row: PickedLeaf) => {
    if (disabledReason(row) !== null) return;
    if (!multiple) {
      onPick([row]);
      onClose();
      return;
    }
    setChosen((previous) => {
      if (previous.some((entry) => entry.leaf === row.leaf)) {
        setNotice(null);
        return previous.filter((entry) => entry.leaf !== row.leaf);
      }
      if (capacity !== null && previous.length >= capacity) {
        setNotice(t("relation.capacity", { k: capacity }));
        return previous;
      }
      setNotice(null);
      return [...previous, row];
    });
  };

  const focusOption = (index: number) => {
    const rows = page?.rows ?? [];
    if (rows.length === 0) return;
    const next = Math.max(0, Math.min(index, rows.length - 1));
    setActive(next);
    options.current.get(next)?.focus();
  };

  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      focusOption(active);
    }
  };

  const onOptionKey = (event: KeyboardEvent<HTMLDivElement>, index: number, row: PickedLeaf) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        focusOption(index + 1);
        break;
      case "ArrowUp":
        event.preventDefault();
        if (index === 0) searchRef.current?.focus();
        else focusOption(index - 1);
        break;
      case "Home":
        event.preventDefault();
        focusOption(0);
        break;
      case "End":
        event.preventDefault();
        focusOption((page?.rows.length ?? 1) - 1);
        break;
      case "Enter":
      case " ":
        event.preventDefault();
        activate(row);
        break;
      default:
        break;
    }
  };

  const rows = page?.rows ?? [];
  const createLabel =
    create === null || create === undefined ? null : pickLabel(create.type.label, language);

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <div className="flex min-w-48 flex-1 flex-col gap-1">
          <label htmlFor={`${baseId}-search`} className="text-base font-medium text-text">
            {t("relation.search")}
          </label>
          <input
            ref={searchRef}
            id={`${baseId}-search`}
            type="search"
            value={query}
            onKeyDown={onSearchKey}
            onChange={(event) => {
              const next = event.target.value;
              setQuery(next);
              clearTimeout(timer.current);
              timer.current = setTimeout(() => {
                void load(next, type, 1, false);
              }, PICKER_SEARCH_DEBOUNCE_MS);
            }}
            className={INPUT}
          />
        </div>
        {typeOptions.length > 1 ? (
          <div className="flex flex-col gap-1">
            <span id={`${baseId}-type`} className="text-base font-medium text-text">
              {t("relation.typeFilter")}
            </span>
            <SelectControl
              id={`${baseId}-type-select`}
              labelledBy={`${baseId}-type`}
              value={type}
              options={[
                { value: "", label: t("relation.allTypes") },
                ...typeOptions.map((candidate) => ({
                  value: candidate.handle,
                  label: pickLabel(candidate.label, language),
                })),
              ]}
              onValueChange={(next) => {
                setType(next);
                clearTimeout(timer.current);
                void load(query, next, 1, false);
              }}
            />
          </div>
        ) : null}
      </div>
      <div
        role="listbox"
        aria-label={title}
        aria-multiselectable={multiple ? true : undefined}
        aria-busy={page === null && failed === null ? true : undefined}
        className="flex max-h-96 flex-col overflow-y-auto rounded-md border border-border-default"
      >
        {rows.map((row, index) => {
          const reason = disabledReason(row);
          const isChosen = chosen.some((entry) => entry.leaf === row.leaf);
          const status = statusOf(row);
          const optionId = `${baseId}-option-${String(index)}`;
          return (
            <div
              key={row.leaf}
              ref={(element) => {
                if (element === null) options.current.delete(index);
                else options.current.set(index, element);
              }}
              id={optionId}
              role="option"
              tabIndex={index === active ? 0 : -1}
              aria-selected={multiple ? isChosen : false}
              aria-disabled={reason === null ? undefined : true}
              aria-labelledby={`${optionId}-title`}
              aria-describedby={`${optionId}-meta`}
              onClick={() => {
                setActive(index);
                activate(row);
              }}
              onKeyDown={(event) => {
                onOptionKey(event, index, row);
              }}
              onFocus={() => {
                setActive(index);
              }}
              className="flex cursor-default items-center gap-3 border-b border-border-default px-3 py-2 outline-none last:border-b-0 hover:bg-surface-sunken focus:bg-surface-sunken aria-disabled:text-muted aria-selected:bg-accent-subtle"
            >
              <span id={`${optionId}-title`} className="min-w-0 flex-1 truncate text-base">
                {row.title === "" ? t("common.untitled") : row.title}
              </span>
              <span id={`${optionId}-meta`} className="flex items-center gap-3 text-sm text-muted">
                <span>{row.path ?? "—"}</span>
                {status === null ? null : <StatusBadge status={status} />}
                {reason === null ? null : <span>{reason}</span>}
              </span>
            </div>
          );
        })}
        {page !== null && rows.length === 0 ? (
          <p className="px-3 py-2 text-base text-muted">{t("relation.noResults")}</p>
        ) : null}
      </div>
      {failed === null ? null : (
        <ReadFailureAlert
          failure={readFailure(failed.error)}
          onRetry={() => {
            // The button goes away with the error: the focus returns to the field.
            searchRef.current?.focus();
            failed.retry();
          }}
        />
      )}
      <p role="status" className="text-sm text-muted">
        {notice}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        {page !== null && rows.length < page.total ? (
          <Button
            onClick={() => {
              void load(query, type, page.page + 1, true);
            }}
          >
            {t("relation.showMore")}
          </Button>
        ) : null}
        <span className="flex-1" />
        {createLabel === null ? null : (
          <Button
            onClick={() => {
              setCreating(true);
            }}
          >
            {t("relation.createNew", { type: createLabel })}
          </Button>
        )}
        {multiple ? (
          <Button
            variant="primary"
            disabled={chosen.length === 0}
            onClick={() => {
              onPick(chosen);
              onClose();
            }}
          >
            {t("relation.addN", { n: chosen.length })}
          </Button>
        ) : null}
      </div>
      {create === null || create === undefined ? null : (
        <CreateSlideOver
          open={creating}
          type={create.type}
          site={site}
          parent={create.parent}
          onCancel={() => {
            setCreating(false);
          }}
          onCreated={(row) => {
            setCreating(false);
            onPick([row]);
            onClose();
          }}
        />
      )}
    </div>
  );
}

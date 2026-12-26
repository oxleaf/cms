import { useState } from "react";
import { t } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { DialogActions } from "../ui/DialogActions";
import { Select, type SelectOption } from "../ui/Select";

/** One filter of a list: its query parameter, and its options with the one that filters nothing. */
export interface ListFilter {
  name: string;
  label: string;
  value: string;
  options: readonly SelectOption<string>[];
}

/** How the two directions of a sort read: a date, a text, or anything else. */
export type SortKind = "date" | "text" | "other";

export interface SortColumn {
  value: string;
  label: string;
  kind: SortKind;
}

export interface ListSort {
  column: string;
  descending: boolean;
}

function orderOptions(kind: SortKind): SelectOption<"ascending" | "descending">[] {
  if (kind === "date") {
    return [
      { value: "descending", label: t("list.order.newest") },
      { value: "ascending", label: t("list.order.oldest") },
    ];
  }
  return [
    {
      value: "ascending",
      label: kind === "text" ? t("list.order.az") : t("list.order.ascending"),
    },
    {
      value: "descending",
      label: kind === "text" ? t("list.order.za") : t("list.order.descending"),
    },
  ];
}

/**
 * The filters and the sort of a list on a phone, in a sheet. The choices are a draft until "Apply
 * filters"; closing the sheet drops them. `onClear` is absent while nothing is filtered.
 */
export function ListFilterSheet({
  filters,
  columns,
  sort,
  onApply,
  onClear,
  onClose,
}: {
  filters: readonly ListFilter[];
  columns: readonly SortColumn[];
  sort: ListSort;
  onApply: (values: Readonly<Record<string, string>>, sort: ListSort) => void;
  onClear?: () => void;
  onClose: () => void;
}) {
  const [values, setValues] = useState<Readonly<Record<string, string>>>(() =>
    Object.fromEntries(filters.map((filter) => [filter.name, filter.value])),
  );
  const [order, setOrder] = useState(sort);
  const kind = columns.find((column) => column.value === order.column)?.kind ?? "other";
  return (
    <Dialog
      open
      closeButton
      title={t("list.filterAndSort")}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <form
        className="flex flex-col gap-3.5"
        onSubmit={(event) => {
          event.preventDefault();
          onApply(values, order);
        }}
      >
        {filters.map((filter) => (
          <Select
            key={filter.name}
            label={filter.label}
            value={values[filter.name] ?? filter.value}
            options={filter.options}
            onValueChange={(value) => {
              setValues((current) => ({ ...current, [filter.name]: value }));
            }}
          />
        ))}
        {columns.length === 0 ? null : (
          <>
            <Select
              label={t("list.sortBy")}
              value={order.column}
              options={columns}
              onValueChange={(column) => {
                setOrder((current) => ({ ...current, column }));
              }}
            />
            <Select
              label={t("list.order")}
              value={order.descending ? "descending" : "ascending"}
              options={orderOptions(kind)}
              onValueChange={(value) => {
                setOrder((current) => ({ ...current, descending: value === "descending" }));
              }}
            />
          </>
        )}
        <DialogActions>
          {onClear === undefined ? null : (
            <Button onClick={onClear}>{t("list.clearFilters")}</Button>
          )}
          <Button type="submit" variant="primary">
            {t("list.applyFilters")}
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}

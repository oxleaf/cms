import type { Modifier } from "@dnd-kit/core";
import { GripVertical, MoreHorizontal } from "lucide-react";
import type { CSSProperties, ReactNode, Ref } from "react";
import type { FieldDescription, GroupDescription } from "../../data/schema";
import { pickLabel, t, useLanguage } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { Menu, type MenuItem } from "../../ui/Menu";
import { Table, Th } from "../../ui/Table";
import { VisuallyHidden } from "../../ui/VisuallyHidden";
import { Field } from "../Field";
import { timeZone } from "../fields/DateTimeField";
import { childPath } from "../paths";
import type { FieldPath } from "../types";
import type { DragHandle } from "./ItemCard";

/** The least width of a column, so that a narrow form scrolls the table instead of its cells. */
const MIN_WIDTHS: Readonly<Record<string, string>> = {
  text: "min-w-40",
  number: "min-w-32",
  boolean: "min-w-16",
  "date-time": "min-w-40",
  email: "min-w-48",
  select: "min-w-36",
};

/** Rows move up and down among the rows only: a drag beyond them would scroll the table. */
export const withinRows: Modifier = ({ transform, draggingNodeRect, containerNodeRect }) => {
  if (draggingNodeRect === null || containerNodeRect === null) return { ...transform, x: 0 };
  const up = containerNodeRect.top - draggingNodeRect.top;
  const down = containerNodeRect.bottom - draggingNodeRect.bottom;
  return { ...transform, x: 0, y: Math.min(Math.max(transform.y, up), down) };
};

/** The page scrolls along with a drag, the table does not: sideways it would never stop. */
export function scrollsInDrag(element: Element): boolean {
  return !element.hasAttribute("data-item-table");
}

/** The help text of a column: the field's own, and the time zone of a date with a time. */
function columnHelp(field: FieldDescription, language: Parameters<typeof pickLabel>[1]): string[] {
  const help = field.help === null ? [] : [pickLabel(field.help, language)];
  return field.type === "date-time" && field.options["precision"] !== "date"
    ? [...help, t("field.timeZone", { zone: timeZone() })]
    : help;
}

function helpId(id: string, field: FieldDescription): string {
  return `${id}-${field.handle}-column-help`;
}

/** The items of a list as a table: a column per field of the group, with its label and help. */
export function ItemTable({
  id,
  caption,
  group,
  editable,
  children,
}: {
  /** The DOM id of the list field. */
  id: string;
  caption: string;
  group: GroupDescription;
  editable: boolean;
  children: ReactNode;
}) {
  const language = useLanguage();
  return (
    // The row numbers stay in view; a cell that takes focus scrolls clear of them. A reader's table
    // has no control that takes focus, so there the box itself does, to scroll with the keyboard.
    <div
      data-item-table
      className="scroll-pl-20 overflow-x-auto"
      {...(editable ? {} : { tabIndex: 0, role: "region", "aria-label": caption })}
    >
      <Table caption={caption}>
        <thead>
          <tr>
            <Th className="sticky left-0 z-10 w-px">
              <VisuallyHidden>{t("table.row")}</VisuallyHidden>
            </Th>
            {group.fields.map((field) => {
              const help = columnHelp(field, language);
              return (
                <Th key={field.handle} className={`py-2 align-top ${MIN_WIDTHS[field.type] ?? ""}`}>
                  {pickLabel(field.label, language)}
                  {field.required ? (
                    <span aria-hidden="true" className="ml-0.5 text-danger">
                      *
                    </span>
                  ) : null}
                  {help.length === 0 ? null : (
                    <span id={helpId(id, field)} className="block font-normal">
                      {help.join(" ")}
                    </span>
                  )}
                </Th>
              );
            })}
            {editable ? (
              <Th className="w-px">
                <VisuallyHidden>{t("table.actions")}</VisuallyHidden>
              </Th>
            ) : null}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </Table>
    </div>
  );
}

/** One item as a row: its number with the drag handle, a cell per field, and its actions. */
export function TableRow({
  id,
  group,
  name,
  path,
  row,
  actions,
  handle,
  nodeRef,
  style,
  handleId,
  menuFinalFocus,
}: {
  /** The DOM id of the list field. */
  id: string;
  group: GroupDescription;
  /** The form's name of the item. */
  name: string;
  path: FieldPath;
  /** The number of the row, from 1. */
  row: number;
  actions: readonly MenuItem[];
  handle: DragHandle | null;
  nodeRef: Ref<HTMLTableRowElement>;
  style: CSSProperties;
  /** The DOM id of the drag handle. */
  handleId: string;
  /** Where focus goes when the actions menu closes; `true` for the actions button. */
  menuFinalFocus: () => boolean;
}) {
  const language = useLanguage();
  return (
    <tr ref={nodeRef} style={style} className="border-b border-border-default bg-surface align-top">
      <th
        scope="row"
        className="sticky left-0 z-10 bg-surface px-2 py-1.5 text-sm font-normal text-muted"
      >
        <span className="flex h-8 items-center gap-1">
          {handle === null ? null : (
            <button
              ref={handle.ref}
              id={handleId}
              type="button"
              {...handle.props}
              aria-label={t("table.reorder", { n: row })}
              className="inline-flex size-7 cursor-grab items-center justify-center rounded-sm hover:bg-surface-sunken"
            >
              <Icon icon={GripVertical} name="grip-vertical" />
            </button>
          )}
          {row}
        </span>
      </th>
      {group.fields.map((field) => (
        <td key={field.handle} className="px-1.5 py-1.5">
          <Field
            field={field}
            name={`${name}.${field.handle}`}
            path={childPath(path, { field: field.handle })}
            cell={{
              row,
              helpId: columnHelp(field, language).length === 0 ? null : helpId(id, field),
            }}
          />
        </td>
      ))}
      {actions.length === 0 ? null : (
        <td className="px-1.5 py-1.5">
          <Menu
            label={t("table.actionsFor", { n: row })}
            trigger={<Icon icon={MoreHorizontal} name="more-horizontal" />}
            items={actions}
            finalFocus={menuFinalFocus}
          />
        </td>
      )}
    </tr>
  );
}

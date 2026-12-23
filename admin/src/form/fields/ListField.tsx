import {
  closestCenter,
  DndContext,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
  type DragEndEvent,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { useEffect, useRef, useState } from "react";
import { groupOf, type GroupDescription, stringOption } from "../../data/schema";
import { pickLabel, t, useLanguage } from "../../i18n";
import { focusWhenPresent } from "../../lib/focus";
import { Button } from "../../ui/Button";
import { cloneWithNewUids, insertAt, moveTo, newItem, removeByUid } from "../blocks/ops";
import { ItemCard } from "../blocks/ItemCard";
import { ItemTable, scrollsInDrag, TableRow, withinRows } from "../blocks/ItemTable";
import { SortableItem, useReorderAnnouncements } from "../blocks/sortable";
import { takeExpand, useExpandOnReveal } from "../blocks/reveal";
import { itemSummary } from "../blocks/summary";
import {
  controlId,
  Field,
  useControlProps,
  useFieldValue,
  useFormContext,
  useRenderProbe,
} from "../Field";
import { childPath, formatFieldPath } from "../paths";
import type { FieldProps } from "../registry";
import type { FieldPath, StoredItem } from "../types";

/** Up to this many items a list starts expanded. */
const EXPANDED_UP_TO = 10;

/** The collapse entries that expand the items `uids`. */
function expanded(uids: readonly string[]): Record<string, boolean> {
  return Object.fromEntries(uids.map((uid) => [uid, false] as const));
}

function itemsOf(value: unknown): StoredItem[] {
  return Array.isArray(value)
    ? (value as unknown[]).filter(
        (item): item is StoredItem =>
          typeof item === "object" &&
          item !== null &&
          typeof (item as StoredItem)["_uid"] === "string",
      )
    : [];
}

/**
 * List of structs: each item a collapsible card with the group's fields, a summary, a drag handle,
 * an actions menu, and "Add {label}" below; the count against the maximum. Writes the items in list
 * order; new and duplicated items get new `_uid`s. A list declared `table` shows its items as the
 * rows of a table instead, always open.
 */
export function ListField(props: FieldProps) {
  useRenderProbe(props.name, "ListField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const { form, idPrefix } = useFormContext();
  const language = useLanguage();
  const group: GroupDescription | null = groupOf(form.schema, stringOption(props.field, "group"));
  const items = itemsOf(value);
  // The items as they are when a control acts: a second click may come before the next render.
  const current = () => itemsOf(form.getValue(props.name));
  const label = group === null ? "" : pickLabel(group.label, language);
  const max = typeof props.field.options["max"] === "number" ? props.field.options["max"] : null;
  const atMax = max !== null && items.length >= max;
  // A failed save or publish expands the items with problems; a summary link expands the item on
  // its path (UX 5.9), as in a blocks field.
  const revealKey = `${idPrefix ?? ""}${formatFieldPath(props.path)}`;
  const uids = () => current().map((item) => item["_uid"]);
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>(() =>
    expanded(takeExpand(form, revealKey, props.path, uids())),
  );
  useExpandOnReveal(form, revealKey, props.path, uids, (list) => {
    setCollapsed((previous) => ({ ...previous, ...expanded(list) }));
  });
  const focusItem = useRef<string | null>(null);
  const editable = !props.disabled;
  const table = props.field.options["table"] === true;

  const sensors = useSensors(
    useSensor(PointerSensor),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const announcements = useReorderAnnouncements(
    items.map((item) => item["_uid"]),
    () => label,
  );

  const firstFieldId = (path: FieldPath): string | null => {
    const first = group?.fields[0];
    return first === undefined
      ? null
      : controlId(childPath(path, { field: first.handle }), idPrefix ?? "");
  };

  // A new item's first field takes focus once it is rendered.
  useEffect(() => {
    const uid = focusItem.current;
    if (uid === null) return;
    const id = firstFieldId(childPath(props.path, { uid }));
    const element = id === null ? null : document.getElementById(id);
    if (element === null) return;
    focusItem.current = null;
    element.focus();
  });

  const onDragEnd = (event: DragEndEvent) => {
    const { active, over } = event;
    if (over === null || active.id === over.id) return;
    const list = current();
    const to = list.findIndex((item) => item["_uid"] === over.id);
    setValue(moveTo(list, String(active.id), to));
  };

  const add = () => {
    const list = current();
    if (group === null || (max !== null && list.length >= max)) return;
    const item = newItem(group);
    setValue([...list, item]);
    setCollapsed((previous) => ({ ...previous, [item["_uid"]]: false }));
    focusItem.current = item["_uid"];
  };

  // Removing an item takes its menu button away, so focus goes to the next item's handle, else to
  // "Add"; the closing menu then leaves it there.
  const ownFocus = useRef(false);
  const menuFinalFocus = () => {
    const own = ownFocus.current;
    ownFocus.current = false;
    return !own;
  };
  const addId = `${props.id}-add`;
  const handleIdOf = (uid: string) =>
    `${controlId(childPath(props.path, { uid }), idPrefix ?? "")}-handle`;
  const remove = (uid: string) => {
    const { list, index } = removeByUid(current(), uid);
    setValue(list);
    const next = list[index] ?? list[index - 1];
    ownFocus.current = true;
    focusWhenPresent(next === undefined ? addId : handleIdOf(next["_uid"]));
  };

  const maxId = `${props.id}-max`;
  const caption = pickLabel(props.field.label, language);
  const rows = items.map((item, index) => {
    const path = childPath(props.path, { uid: item["_uid"] });
    const isCollapsed = collapsed[item["_uid"]] ?? items.length > EXPANDED_UP_TO;
    const actions = editable
      ? [
          {
            label: t("blocks.moveUp"),
            disabled: index === 0,
            onSelect: () => {
              setValue(moveTo(current(), item["_uid"], index - 1));
            },
          },
          {
            label: t("blocks.moveDown"),
            disabled: index === items.length - 1,
            onSelect: () => {
              setValue(moveTo(current(), item["_uid"], index + 1));
            },
          },
          {
            label: t("blocks.duplicate"),
            disabled: atMax,
            onSelect: () => {
              const copy = cloneWithNewUids(item);
              setValue(insertAt(current(), copy, index + 1));
            },
          },
          {
            label: t("blocks.remove"),
            onSelect: () => {
              remove(item["_uid"]);
            },
          },
        ]
      : [];
    return (
      <SortableItem key={item["_uid"]} uid={item["_uid"]} disabled={!editable}>
        {({ nodeRef, style, handle }) =>
          table && group !== null ? (
            <TableRow
              id={props.id}
              group={group}
              name={`${props.name}[${String(index)}]`}
              path={path}
              row={index + 1}
              actions={actions}
              handle={handle}
              nodeRef={nodeRef}
              style={style}
              handleId={handleIdOf(item["_uid"])}
              menuFinalFocus={menuFinalFocus}
            />
          ) : (
            <ItemCard
              label={label}
              summary={group === null ? "" : itemSummary(item, group)}
              path={path}
              collapsed={isCollapsed}
              onToggle={() => {
                setCollapsed((previous) => ({ ...previous, [item["_uid"]]: !isCollapsed }));
              }}
              actions={actions}
              handle={handle}
              nodeRef={nodeRef}
              style={style}
              handleId={handleIdOf(item["_uid"])}
              menuFinalFocus={menuFinalFocus}
            >
              {(group?.fields ?? []).map((field) => (
                <Field
                  key={field.handle}
                  field={field}
                  name={`${props.name}[${String(index)}].${field.handle}`}
                  path={childPath(path, { field: field.handle })}
                />
              ))}
            </ItemCard>
          )
        }
      </SortableItem>
    );
  });
  return (
    <div id={props.id} tabIndex={-1} className="flex flex-col gap-2">
      <p className="text-sm text-muted">
        {max === null
          ? t("list.countPlain", { count: items.length })
          : t("blocks.count", { count: items.length, max })}
      </p>
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragEnd={onDragEnd}
        accessibility={{ announcements }}
        {...(table ? { modifiers: [withinRows], autoScroll: { canScroll: scrollsInDrag } } : {})}
      >
        <SortableContext
          items={items.map((item) => item["_uid"])}
          strategy={verticalListSortingStrategy}
        >
          {table && group !== null && items.length > 0 ? (
            <ItemTable id={props.id} caption={caption} group={group} editable={editable}>
              {rows}
            </ItemTable>
          ) : (
            rows
          )}
        </SortableContext>
      </DndContext>
      {editable && group !== null ? (
        <div className="flex flex-col items-start gap-1">
          <Button
            id={addId}
            aria-disabled={atMax ? true : undefined}
            aria-describedby={atMax ? maxId : undefined}
            onClick={add}
            // Focus stays in the field being edited until the new item takes it: a problem the
            // field shows when it loses focus would otherwise move this button under the pointer.
            onMouseDown={(event) => {
              event.preventDefault();
            }}
            onBlur={() => {
              control.onBlur();
            }}
          >
            {t("blocks.addType", { label })}
          </Button>
          {atMax ? (
            <p id={maxId} className="text-sm text-muted">
              {t("blocks.max", { max })}
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

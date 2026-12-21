import {
  closestCenter,
  DndContext,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
  type DragEndEvent,
  type DragOverEvent,
  type DragStartEvent,
} from "@dnd-kit/core";
import {
  SortableContext,
  sortableKeyboardCoordinates,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { useRef, useState, useSyncExternalStore } from "react";
import { blockOf, type BlockDescription, type FieldDescription } from "../../data/schema";
import { pickLabel, t, useLanguage } from "../../i18n";
import { focusWhenPresent } from "../../lib/focus";
import { Button } from "../../ui/Button";
import { useToasts } from "../../ui/Toast";
import { AddBlockPopover } from "../blocks/AddBlockPopover";
import {
  clipboardSnapshot,
  copyBlock,
  pasteBlock,
  readClipboard,
  subscribeClipboard,
} from "../blocks/clipboard";
import {
  collapseKey,
  isCollapsed,
  readCollapse,
  writeCollapse,
  writeCollapseMany,
} from "../blocks/collapse";
import { ItemCard } from "../blocks/ItemCard";
import { cloneWithNewUids, insertAt, moveTo, newBlock, removeByUid } from "../blocks/ops";
import { takeExpand, useExpandOnReveal } from "../blocks/reveal";
import { SortableItem, useReorderAnnouncements } from "../blocks/sortable";
import { blockSummary } from "../blocks/summary";
import {
  controlId,
  Field,
  useControlProps,
  useFieldValue,
  useFormContext,
  useRenderProbe,
} from "../Field";
import { useFormState } from "../model";
import { childPath, formatFieldPath, toFormName } from "../paths";
import type { FieldProps } from "../registry";
import type { FieldPath, StoredBlock } from "../types";

function blocksOf(value: unknown): StoredBlock[] {
  return Array.isArray(value)
    ? (value as unknown[]).filter(
        (item): item is StoredBlock =>
          typeof item === "object" &&
          item !== null &&
          typeof (item as StoredBlock)["_uid"] === "string",
      )
    : [];
}

function strings(value: unknown): string[] {
  return Array.isArray(value)
    ? (value as unknown[]).filter((item): item is string => typeof item === "string")
    : [];
}

/**
 * Blocks: the allowed blocks of the field, nested where a block has a blocks field of its own.
 * Blocks are added through "Add block" (or "Add {label}" when one type is allowed), reordered by
 * dragging or with the keyboard, and moved, inserted, duplicated, copied, pasted and removed from
 * each block's actions. A block's collapse state is kept per leaf, site and field on this device.
 */
export function BlocksField(props: FieldProps) {
  useRenderProbe(props.name, "BlocksField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const { form, leaf, idPrefix } = useFormContext();
  const toasts = useToasts();
  const language = useLanguage();
  const blocks = blocksOf(value);
  const current = () => blocksOf(form.getValue(props.name));
  const allowed = strings(props.field.options["blocks"]);
  const max = typeof props.field.options["max"] === "number" ? props.field.options["max"] : null;
  const atMax = max !== null && blocks.length >= max;
  const editable = !props.disabled;
  const pathKey = formatFieldPath(props.path);
  const key = collapseKey(leaf ?? "new", form.site, pathKey);
  const [adding, setAdding] = useState<{ index: number; anchor: Element | null } | null>(null);
  const [dragging, setDragging] = useState<{ active: string; over: string | null } | null>(null);
  const [announcement, setAnnouncement] = useState("");
  const clipboardText = useSyncExternalStore(subscribeClipboard, clipboardSnapshot, () => null);
  const single = allowed.length === 1 ? blockOf(form.schema, allowed[0] ?? "") : null;
  const domId = (uid: string) => controlId(childPath(props.path, { uid }), idPrefix ?? "");
  const addId = `${props.id}-add`;
  const maxId = `${props.id}-max`;
  const pasteReasonId = `${props.id}-paste-reason`;

  const labelOf = (type: string): string => {
    const description = blockOf(form.schema, type);
    return description === null ? type : pickLabel(description.label, language);
  };
  const labelOfUid = (uid: string): string => {
    const block = blocks.find((candidate) => candidate["_uid"] === uid);
    return block === undefined ? "" : labelOf(block["_type"]);
  };

  // A failed save or publish expands the blocks with problems; a summary link expands the blocks
  // on its path (UX 5.9). A field mounted after such an event (inside a block that just expanded)
  // handles it when it starts.
  const revealKey = `${idPrefix ?? ""}${pathKey}`;
  const uids = () => current().map((block) => block["_uid"]);
  const [collapse, setCollapse] = useState(() => {
    const expand = takeExpand(form, revealKey, props.path, uids());
    return expand.length > 0 ? writeCollapseMany(key, expand, false) : readCollapse(key);
  });
  useExpandOnReveal(form, revealKey, props.path, uids, (expand) => {
    setCollapse(writeCollapseMany(key, expand, false));
  });

  const expandBlock = (uid: string) => {
    setCollapse(writeCollapse(key, uid, false));
  };

  /** Focuses the first field, or the drag handle for a block without fields. */
  const focusFirstField = (block: StoredBlock) => {
    const first = blockOf(form.schema, block["_type"])?.fields[0];
    if (first === undefined) {
      focusWhenPresent(`${domId(block["_uid"])}-handle`);
      return;
    }
    focusWhenPresent(
      controlId(
        childPath(childPath(props.path, { uid: block["_uid"] }), { field: first.handle }),
        idPrefix ?? "",
      ),
    );
  };

  const insert = (type: BlockDescription, index: number) => {
    const list = current();
    if (max !== null && list.length >= max) return;
    const block = newBlock(type);
    setValue(insertAt(list, block, index));
    expandBlock(block["_uid"]);
    focusFirstField(block);
  };

  const openAdd = (index: number, anchor: Element | null) => {
    if (atMax) return;
    if (single !== null) {
      insert(single, index);
      return;
    }
    setAdding({ index, anchor });
  };

  const duplicate = (block: StoredBlock, index: number) => {
    const list = current();
    if (max !== null && list.length >= max) return;
    const copy = cloneWithNewUids(block);
    setValue(insertAt(list, copy, index + 1));
    expandBlock(copy["_uid"]);
    setAnnouncement(t("field.duplicated", { label: labelOf(block["_type"]) }));
    focusWhenPresent(`${domId(copy["_uid"])}-handle`);
  };

  const remove = (block: StoredBlock) => {
    const { list, removed, index } = removeByUid(current(), block["_uid"]);
    setValue(list);
    const label = labelOf(block["_type"]);
    const fieldPath = props.path;
    toasts.success(t("field.removed", { label }), {
      label: t("field.undo"),
      // The field is found by its stable path when "Undo" is activated: an ancestor block may have
      // moved or gone since, and the field's name holds the indexes of the moment of removal.
      onClick: () => {
        const name = toFormName(fieldPath, form.values);
        if (name === null) return;
        form.setValue(name, insertAt(blocksOf(form.getValue(name)), removed, index));
      },
    });
    const next = list[index] ?? list[index - 1];
    focusWhenPresent(next === undefined ? addId : `${domId(next["_uid"])}-handle`);
  };

  const copy = (block: StoredBlock) => {
    copyBlock(block);
    toasts.success(t("blocks.copied", { label: labelOf(block["_type"]) }));
  };

  const entry = clipboardText === null ? null : readClipboard();
  const pasteAllowed = entry !== null && allowed.includes(entry.type);
  const canPasteHere = pasteAllowed && !atMax;
  const pasteReason =
    entry !== null && !pasteAllowed
      ? t("blocks.notAllowed", { label: labelOf(entry.type) })
      : atMax && entry !== null
        ? t("blocks.max", { max })
        : null;

  const paste = () => {
    if (!canPasteHere) return;
    const block = pasteBlock();
    if (block === null) return;
    setValue([...current(), block]);
    expandBlock(block["_uid"]);
    // A block copied on another leaf or site can refer to leaves and assets this form's reference
    // store does not know yet.
    void form.resolveRefs();
  };

  const ids = blocks.map((block) => block["_uid"]);
  const allCollapsed = (collapsed: boolean) => {
    setCollapse(writeCollapseMany(key, ids, collapsed));
  };

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const announcements = useReorderAnnouncements(ids, labelOfUid);
  const onDragStart = (event: DragStartEvent) => {
    setDragging({ active: String(event.active.id), over: null });
  };
  const onDragOver = (event: DragOverEvent) => {
    setDragging({
      active: String(event.active.id),
      over: event.over === null ? null : String(event.over.id),
    });
  };
  const onDragEnd = (event: DragEndEvent) => {
    setDragging(null);
    const { active, over } = event;
    if (over === null || active.id === over.id) return;
    const list = current();
    const to = list.findIndex((block) => block["_uid"] === over.id);
    setValue(moveTo(list, String(active.id), to));
  };

  const indicatorAt = (uid: string): "before" | "after" | null => {
    if (dragging === null || dragging.over !== uid || dragging.over === dragging.active)
      return null;
    const from = ids.indexOf(dragging.active);
    const to = ids.indexOf(uid);
    return to < from ? "before" : "after";
  };

  return (
    <div id={props.id} tabIndex={-1} className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <p className="text-sm text-muted">
          {max === null
            ? t("blocks.countPlain", { count: blocks.length })
            : t("blocks.count", { count: blocks.length, max })}
        </p>
        <span className="flex-1" />
        <Button
          variant="ghost"
          onClick={() => {
            allCollapsed(true);
          }}
        >
          {t("blocks.collapseAll")}
        </Button>
        <Button
          variant="ghost"
          onClick={() => {
            allCollapsed(false);
          }}
        >
          {t("blocks.expandAll")}
        </Button>
        {editable ? (
          <>
            <Button
              aria-disabled={canPasteHere ? undefined : true}
              aria-describedby={pasteReason === null ? undefined : pasteReasonId}
              onClick={paste}
            >
              {t("blocks.paste")}
            </Button>
            {pasteReason === null ? null : (
              <span id={pasteReasonId} className="sr-only">
                {pasteReason}
              </span>
            )}
            <Button
              id={addId}
              aria-disabled={atMax ? true : undefined}
              aria-describedby={
                [control["aria-describedby"], atMax ? maxId : null].filter(Boolean).join(" ") ||
                undefined
              }
              onClick={(event) => {
                openAdd(blocks.length, event.currentTarget);
              }}
              onBlur={() => {
                control.onBlur();
              }}
            >
              {single === null
                ? t("blocks.add")
                : t("blocks.addType", { label: pickLabel(single.label, language) })}
            </Button>
          </>
        ) : null}
      </div>
      {atMax ? (
        <p id={maxId} className="text-sm text-muted">
          {t("blocks.max", { max })}
        </p>
      ) : null}
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragStart={onDragStart}
        onDragOver={onDragOver}
        onDragEnd={onDragEnd}
        onDragCancel={() => {
          setDragging(null);
        }}
        accessibility={{ announcements }}
      >
        <SortableContext items={ids} strategy={verticalListSortingStrategy}>
          <div className="flex flex-col gap-2">
            {blocks.map((block, index) => (
              <BlockItem
                key={block["_uid"]}
                block={block}
                index={index}
                count={blocks.length}
                fieldName={props.name}
                fieldPath={props.path}
                domId={domId(block["_uid"])}
                label={labelOf(block["_type"])}
                collapsed={isCollapsed(collapse, block["_uid"], blocks.length)}
                onToggle={(collapsed) => {
                  setCollapse(writeCollapse(key, block["_uid"], collapsed));
                }}
                editable={editable}
                atMax={atMax}
                indicator={indicatorAt(block["_uid"])}
                onMove={(to) => {
                  setValue(moveTo(current(), block["_uid"], to));
                }}
                onInsert={(at, anchor) => {
                  openAdd(at, anchor);
                }}
                onDuplicate={() => {
                  duplicate(block, index);
                }}
                onCopy={() => {
                  copy(block);
                }}
                onRemove={() => {
                  remove(block);
                }}
              />
            ))}
          </div>
        </SortableContext>
      </DndContext>
      <span role="status" className="sr-only">
        {announcement}
      </span>
      {editable ? (
        <AddBlockPopover
          open={adding !== null}
          anchor={adding?.anchor ?? null}
          field={props.field}
          onChoose={(type) => {
            const at = adding?.index ?? blocks.length;
            setAdding(null);
            insert(type, at);
          }}
          onClose={() => {
            setAdding(null);
          }}
        />
      ) : null}
    </div>
  );
}

function BlockItem({
  block,
  index,
  count,
  fieldName,
  fieldPath,
  domId,
  label,
  collapsed,
  onToggle,
  editable,
  atMax,
  indicator,
  onMove,
  onInsert,
  onDuplicate,
  onCopy,
  onRemove,
}: {
  block: StoredBlock;
  index: number;
  count: number;
  fieldName: string;
  fieldPath: FieldPath;
  domId: string;
  label: string;
  collapsed: boolean;
  onToggle: (collapsed: boolean) => void;
  editable: boolean;
  atMax: boolean;
  indicator: "before" | "after" | null;
  onMove: (to: number) => void;
  onInsert: (at: number, anchor: Element | null) => void;
  onDuplicate: () => void;
  onCopy: () => void;
  onRemove: () => void;
}) {
  const { form } = useFormContext();
  // The summary reads the reference store (an asset's filename).
  useFormState(form, (state) => state.refsVersion);
  const description = blockOf(form.schema, block["_type"]);
  const path = childPath(fieldPath, { uid: block["_uid"] });
  // Inserting, duplicating and removing move focus themselves: the menu gives none back.
  const ownFocus = useRef(false);
  const actionsId = `${domId}-actions`;
  const anchor = () => document.getElementById(actionsId);
  const actions = editable
    ? [
        {
          label: t("blocks.moveUp"),
          disabled: index === 0,
          onSelect: () => {
            onMove(index - 1);
          },
        },
        {
          label: t("blocks.moveDown"),
          disabled: index === count - 1,
          onSelect: () => {
            onMove(index + 1);
          },
        },
        {
          label: t("blocks.insertAbove"),
          disabled: atMax,
          onSelect: () => {
            ownFocus.current = true;
            onInsert(index, anchor());
          },
        },
        {
          label: t("blocks.insertBelow"),
          disabled: atMax,
          onSelect: () => {
            ownFocus.current = true;
            onInsert(index + 1, anchor());
          },
        },
        {
          label: t("blocks.duplicate"),
          disabled: atMax,
          onSelect: () => {
            ownFocus.current = true;
            onDuplicate();
          },
        },
        { label: t("blocks.copy"), onSelect: onCopy },
        {
          label: t("blocks.remove"),
          onSelect: () => {
            ownFocus.current = true;
            onRemove();
          },
        },
      ]
    : [];
  return (
    <SortableItem uid={block["_uid"]} disabled={!editable}>
      {({ nodeRef, style, handle }) => (
        <ItemCard
          label={label}
          compact={description?.fields.length === 0}
          summary={blockSummary(block, form.schema, form.refs)}
          path={path}
          collapsed={collapsed}
          onToggle={() => {
            onToggle(!collapsed);
          }}
          actions={actions}
          handle={handle}
          nodeRef={nodeRef}
          style={style}
          handleId={`${domId}-handle`}
          actionsId={actionsId}
          menuFinalFocus={() => {
            if (!ownFocus.current) return null;
            ownFocus.current = false;
            return false;
          }}
          before={
            indicator === null ? null : (
              <div
                data-testid="drop-indicator"
                className={
                  indicator === "before"
                    ? "absolute -top-1.5 right-0 left-0 h-0.5 rounded-full bg-accent"
                    : "absolute right-0 -bottom-1.5 left-0 h-0.5 rounded-full bg-accent"
                }
              />
            )
          }
        >
          {(description?.fields ?? []).map((field: FieldDescription) => (
            <div
              key={field.handle}
              className={
                field.type === "blocks" ? "border-l-2 border-border-default pl-3" : undefined
              }
            >
              <Field
                field={field}
                name={`${fieldName}[${String(index)}].${field.handle}`}
                path={childPath(path, { field: field.handle })}
              />
            </div>
          ))}
        </ItemCard>
      )}
    </SortableItem>
  );
}

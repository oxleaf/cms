// Reordering a list with the pointer and the keyboard: the sortable item, and the announcements of
// a reorder in the live region ("{label} lifted. Position {i} of {n}." and the others).

import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import type { Announcements, UniqueIdentifier } from "@dnd-kit/core";
import { useRef, type CSSProperties, type ReactNode } from "react";
import { t } from "../../i18n";
import type { DragHandle } from "./ItemCard";

/** One sortable item: hands its children the node ref, the transform and the drag handle. */
export function SortableItem({
  uid,
  disabled,
  children,
}: {
  uid: string;
  disabled: boolean;
  children: (handle: {
    nodeRef: (node: HTMLElement | null) => void;
    style: CSSProperties;
    handle: DragHandle | null;
  }) => ReactNode;
}) {
  const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition } =
    useSortable({ id: uid, disabled });
  return children({
    nodeRef: setNodeRef,
    style: { transform: CSS.Transform.toString(transform), transition },
    handle: disabled ? null : { ref: setActivatorNodeRef, props: { ...attributes, ...listeners } },
  });
}

/**
 * The announcements of a reorder among `ids`: each item is named by `labelOf(id)` and positions
 * count from 1. Picking an item up puts it over itself, which is no move yet.
 */
export function useReorderAnnouncements(
  ids: readonly string[],
  labelOf: (id: string) => string,
): Announcements {
  const moved = useRef(false);
  const position = (id: UniqueIdentifier) => ids.indexOf(String(id)) + 1;
  const n = ids.length;
  return {
    onDragStart: ({ active }) => {
      moved.current = false;
      return t("field.lifted", { label: labelOf(String(active.id)), i: position(active.id), n });
    },
    onDragOver: ({ active, over }) => {
      if (over === null || (over.id === active.id && !moved.current)) return undefined;
      moved.current = true;
      return t("field.movedTo", { label: labelOf(String(active.id)), i: position(over.id), n });
    },
    onDragEnd: ({ active, over }) =>
      t("field.dropped", {
        label: labelOf(String(active.id)),
        i: position(over?.id ?? active.id),
        n,
      }),
    onDragCancel: ({ active }) =>
      t("field.reorderCancelled", { label: labelOf(String(active.id)), i: position(active.id) }),
  };
}

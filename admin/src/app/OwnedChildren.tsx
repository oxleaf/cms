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
import { ChevronRight, GripVertical, Plus } from "lucide-react";
import { useId, useState } from "react";
import { useData } from "../data/context";
import { contentTypeOf, siteOf, type SchemaDescription } from "../data/schema";
import { useSessionStore } from "../data/session";
import { SortableItem, useReorderAnnouncements } from "../form/blocks/sortable";
import { pickLabel, t, useLanguage } from "../i18n";
import { Button } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { Link } from "../ui/Link";
import { StatusBadge, type Status } from "../ui/StatusBadge";
import { useToasts } from "../ui/Toast";
import { runAction } from "./actions";
import { useAdminRouter } from "./adminRouter";

interface Child {
  leaf: string;
  content_type: string;
  title: string;
  status: Status;
  can_reorder: boolean;
}

export interface OwnedChildrenData {
  add: readonly string[];
  items: readonly Child[];
}

function titleOf(child: Child): string {
  return child.title === "" ? t("common.untitled") : child.title;
}

/** Separate leaves with their own drafts. Only their sibling order is shared across sites. */
export function OwnedChildren({
  records: { add, items },
  parent,
  site,
  schema,
}: {
  records: OwnedChildrenData;
  parent: string;
  site: string;
  schema: SchemaDescription;
}) {
  const heading = useId();
  const router = useAdminRouter();
  const data = useData();
  const session = useSessionStore();
  const toasts = useToasts();
  const language = useLanguage();
  const [saving, setSaving] = useState(false);
  const group = siteOf(schema, site)?.group;
  const sharedOrder =
    group !== undefined && group.sites.length > 1 && items.some((item) => item.can_reorder);
  const ids = items.map((item) => item.leaf);
  const announcements = useReorderAnnouncements(ids, (id) => {
    const item = items.find((child) => child.leaf === id);
    return item === undefined ? "" : titleOf(item);
  });
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const typeLabel = (handle: string) => {
    const type = contentTypeOf(schema, handle);
    return type === null ? handle : pickLabel(type.label, language);
  };
  const reorder = async ({ active, over }: DragEndEvent) => {
    if (over === null || active.id === over.id) return;
    const leaf = String(active.id);
    const target = String(over.id);
    // Routable siblings may sit between these rows. Use an anchor in the complete tree.
    const position =
      ids.indexOf(leaf) < ids.indexOf(target) ? { after: target } : { before: target };
    setSaving(true);
    try {
      await runAction({
        data,
        session,
        toasts,
        perform: () => data.dispatch("leaf_reorder", { leaf, position }),
        successText: () => t("tree.orderSaved"),
        reload: () => router.reload(["owned_children"]),
      });
    } finally {
      setSaving(false);
    }
  };

  return (
    <section
      aria-labelledby={heading}
      className="mt-8 flex flex-col gap-3 border-t border-border-default pt-5"
    >
      <div className="flex flex-wrap items-center gap-2">
        <h2 id={heading} className="mr-auto text-lg font-semibold text-text">
          {t("leaf.children")}
        </h2>
        {add.map((type) => (
          <Button
            key={type}
            onClick={() => {
              void router.navigate(`/admin/sites/${site}/leaves/new?type=${type}&parent=${parent}`);
            }}
          >
            <Icon icon={Plus} name="plus" />
            {t("leaf.create.title", { type: typeLabel(type) })}
          </Button>
        ))}
      </div>
      {sharedOrder ? (
        <p className="text-sm text-muted">{t("leaf.childrenOrder", { group: group.name })}</p>
      ) : null}
      {items.length === 0 ? (
        <p className="text-base text-muted">{t("leaf.childrenEmpty")}</p>
      ) : (
        <DndContext
          sensors={saving ? [] : sensors}
          accessibility={{ announcements }}
          collisionDetection={closestCenter}
          onDragEnd={(event) => void reorder(event)}
        >
          <SortableContext items={ids} strategy={verticalListSortingStrategy}>
            <ol aria-labelledby={heading} aria-busy={saving} className="flex flex-col gap-2">
              {items.map((child) => (
                <SortableItem key={child.leaf} uid={child.leaf} disabled={!child.can_reorder}>
                  {({ nodeRef, style, handle }) => (
                    <li
                      ref={nodeRef}
                      style={style}
                      className="relative flex items-center gap-2 rounded-md border border-border-default bg-surface px-2"
                    >
                      {handle === null ? null : (
                        <button
                          type="button"
                          ref={handle.ref}
                          {...handle.props}
                          aria-label={t("field.reorder", { label: titleOf(child) })}
                          aria-disabled={saving}
                          className="inline-flex size-7 shrink-0 cursor-grab touch-none items-center justify-center rounded-sm text-muted hover:bg-surface-sunken"
                        >
                          <Icon icon={GripVertical} name="grip-vertical" />
                        </button>
                      )}
                      <Link
                        to={`/admin/sites/${site}/leaves/${child.leaf}`}
                        className="flex min-w-0 flex-1 items-center gap-3 px-1 py-2.5"
                      >
                        <span className="flex min-w-0 flex-1 flex-col">
                          <span className="truncate text-base font-medium text-text">
                            {titleOf(child)}
                          </span>
                          <span className="truncate text-sm text-muted">
                            {typeLabel(child.content_type)}
                          </span>
                        </span>
                        <StatusBadge status={child.status} />
                        <Icon icon={ChevronRight} name="chevron-right" />
                      </Link>
                    </li>
                  )}
                </SortableItem>
              ))}
            </ol>
          </SortableContext>
        </DndContext>
      )}
    </section>
  );
}

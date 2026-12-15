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
import { GripVertical, MoreHorizontal } from "lucide-react";
import { useRef, useState } from "react";
import { mayInPanel } from "../../app/access";
import { addPlace } from "../../app/addPlace";
import { useAdminRouter } from "../../app/adminRouter";
import { contentTypeOf, panelSections, siteOf, type SchemaDescription } from "../../data/schema";
import { useSession, type SessionData } from "../../data/session";
import { pickLabel, t, useLanguage } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Menu } from "../../ui/Menu";
import { SortableItem, useReorderAnnouncements } from "../blocks/sortable";
import { useControlProps, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import { useFormState } from "../model";
import { toFormName } from "../paths";
import { LeafRow } from "../references/LeafRow";
import { RelationPicker, type CreateTarget, type PickedLeaf } from "../references/RelationPicker";
import type { LeafSummary } from "../refs";
import type { FieldProps } from "../registry";

/** `ids` with `id` moved to `index`. */
function moveId(ids: readonly string[], id: string, index: number): string[] {
  const rest = ids.filter((candidate) => candidate !== id);
  const at = Math.max(0, Math.min(index, rest.length));
  return [...rest.slice(0, at), id, ...rest.slice(at)];
}

function strings(value: unknown): string[] {
  return Array.isArray(value)
    ? (value as unknown[]).filter((item): item is string => typeof item === "string")
    : [];
}

/**
 * Where "Create new" may create a leaf of one of `types`: the first list panel of the type in the
 * site's group, when the user may edit in it. The panel's root comes from the server.
 */
function createCandidate(
  schema: SchemaDescription,
  session: SessionData | null,
  site: string,
  types: readonly string[],
): { type: string; panel: string } | null {
  const group = siteOf(schema, site)?.group.handle;
  if (group === undefined) return null;
  for (const type of types) {
    const panel = panelSections(schema, group)
      .flatMap((section) => section.panels)
      .find((candidate) => candidate.kind === "list" && candidate.content_type === type);
    if (panel !== undefined && mayInPanel(session, site, panel.handle, "edit")) {
      return { type, panel: panel.handle };
    }
  }
  return null;
}

/**
 * Relation: the chosen leaves as rows with title, content type, path and status, picked through
 * the relation picker. A single field shows "Choose {type}", or the row with "Change" and
 * "Remove"; a multiple field lists rows to reorder with a counter and "Add {type}". Writes leaf
 * identifiers in list order.
 */
export function RelationField(props: FieldProps) {
  useRenderProbe(props.name, "RelationField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const { form } = useFormContext();
  const router = useAdminRouter();
  const session = useSession();
  const language = useLanguage();
  useFormState(form, (state) => state.refsVersion);
  const options = props.field.options;
  const to = strings(options["to"]);
  const multiple = options["multiple"] === true;
  const max = typeof options["max"] === "number" ? options["max"] : null;
  const target = contentTypeOf(form.schema, to[0]);
  const targetLabel =
    target === null ? pickLabel(props.field.label, language) : pickLabel(target.label, language);
  const ids = (
    Array.isArray(value) ? value : value === null || value === undefined ? [] : [value]
  ).filter((id): id is string => typeof id === "string");
  const current = (name = props.name) => {
    const now = form.getValue(name);
    return (Array.isArray(now) ? now : now === null || now === undefined ? [] : [now]).filter(
      (id): id is string => typeof id === "string",
    );
  };
  const [picking, setPicking] = useState(false);
  const [create, setCreate] = useState<CreateTarget | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const editable = !props.disabled;
  const atMax = multiple && max !== null && ids.length >= max;

  const open = (element: HTMLElement | null) => {
    opener.current = element;
    setCreate(null);
    setPicking(true);
    const candidate = createCandidate(form.schema, session, form.site, to);
    const type = candidate === null ? null : contentTypeOf(form.schema, candidate.type);
    if (candidate === null || type === null) return;
    void router
      .screenProps("panel", { site: form.site, panel: candidate.panel }, ["parent"])
      .then((loaded) => {
        const place = addPlace(loaded?.["parent"]);
        if (place === null) return;
        setCreate({ type, parent: "leaf" in place ? place.leaf : null });
      });
  };

  // The field is found by its stable path when the leaves arrive: "Create and select" picks after
  // the create and a lookup, when a newer version may have moved or removed an ancestor block and
  // the field's name holds the indexes of an earlier moment. Leaves for a field that is gone are
  // dropped.
  const fieldPath = props.path;
  const pick = (rows: readonly PickedLeaf[]) => {
    if (rows.length === 0) return;
    form.addRefs({ leaves: Object.fromEntries(rows.map((row) => [row.leaf, row])) });
    const name = toFormName(fieldPath, form.values);
    if (name === null) return;
    if (!multiple) {
      form.setValue(name, rows[0]?.leaf ?? null);
      return;
    }
    const list = current(name);
    form.setValue(name, [
      ...list,
      ...rows.map((row) => row.leaf).filter((id) => !list.includes(id)),
    ]);
  };

  const remove = (id: string) => {
    setValue(multiple ? current().filter((candidate) => candidate !== id) : null);
  };

  const summaryOf = (id: string): LeafSummary | null | undefined => form.refs.leaves.get(id);
  const titleOf = (id: string): string => {
    const summary = summaryOf(id);
    if (summary === null) return t("relation.missing");
    return typeof summary?.title === "string" && summary.title !== ""
      ? summary.title
      : t("common.untitled");
  };

  const sensors = useSensors(
    useSensor(PointerSensor),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const announcements = useReorderAnnouncements(ids, titleOf);
  const onDragEnd = (event: DragEndEvent) => {
    const { active, over } = event;
    if (over === null || active.id === over.id) return;
    const list = current();
    setValue(moveId(list, String(active.id), list.indexOf(String(over.id))));
  };

  const picker = (
    <RelationPicker
      open={picking}
      onClose={() => {
        setPicking(false);
      }}
      title={t("relation.choose", { label: targetLabel })}
      site={form.site}
      contentTypes={to}
      multiple={multiple}
      selected={ids}
      self={form.leaf}
      capacity={multiple && max !== null ? Math.max(0, max - ids.length) : null}
      onPick={pick}
      create={create}
      finalFocus={() => document.getElementById(props.id) ?? opener.current}
    />
  );

  const wiring = {
    "aria-describedby": control["aria-describedby"],
    "aria-invalid": control["aria-invalid"],
    // `aria-required` belongs to inputs, not to the buttons this field's control is made of: the
    // description, which starts with "Required" on a required field (`Field`), says it instead.
    onBlur: () => {
      control.onBlur();
    },
  };

  if (!multiple) {
    const id = ids[0];
    return (
      <div className="flex flex-col gap-2">
        {id === undefined ? (
          editable ? (
            <div>
              <Button
                id={props.id}
                {...wiring}
                onClick={(event) => {
                  open(event.currentTarget);
                }}
              >
                {t("relation.choose", { label: targetLabel })}
              </Button>
            </div>
          ) : (
            <p id={props.id} tabIndex={-1} className="text-base text-muted">
              {t("field.noValue")}
            </p>
          )
        ) : (
          <div className="flex items-center gap-2 rounded-md border border-border-default px-3 py-2">
            <LeafRow id={id} summary={summaryOf(id)} schema={form.schema} site={form.site}>
              {editable ? (
                <>
                  <Button
                    id={props.id}
                    variant="ghost"
                    {...wiring}
                    onClick={(event) => {
                      open(event.currentTarget);
                    }}
                  >
                    {t("relation.change")}
                  </Button>
                  <Button
                    variant="ghost"
                    onClick={() => {
                      remove(id);
                    }}
                  >
                    {t("blocks.remove")}
                  </Button>
                </>
              ) : null}
            </LeafRow>
          </div>
        )}
        {picker}
      </div>
    );
  }

  const maxId = `${props.id}-max`;
  return (
    <div className="flex flex-col gap-2">
      {max === null ? null : (
        <p className="text-sm text-muted">{t("blocks.count", { count: ids.length, max })}</p>
      )}
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragEnd={onDragEnd}
        accessibility={{ announcements }}
      >
        <SortableContext items={ids} strategy={verticalListSortingStrategy}>
          <ul className="flex flex-col gap-2">
            {ids.map((id, index) => (
              <SortableItem key={id} uid={id} disabled={!editable}>
                {({ nodeRef, style, handle }) => (
                  <li
                    ref={nodeRef}
                    style={style}
                    className="flex items-center gap-2 rounded-md border border-border-default bg-surface px-2 py-2"
                  >
                    {handle === null ? null : (
                      <button
                        ref={handle.ref}
                        type="button"
                        {...handle.props}
                        aria-label={t("field.reorder", { label: titleOf(id) })}
                        className="inline-flex size-7 cursor-grab items-center justify-center rounded-sm text-muted hover:bg-surface-sunken"
                      >
                        <Icon icon={GripVertical} name="grip-vertical" />
                      </button>
                    )}
                    <LeafRow id={id} summary={summaryOf(id)} schema={form.schema} site={form.site}>
                      {editable ? (
                        <Menu
                          label={t("field.actionsFor", { label: titleOf(id) })}
                          trigger={<Icon icon={MoreHorizontal} name="more-horizontal" />}
                          items={[
                            {
                              label: t("blocks.moveUp"),
                              disabled: index === 0,
                              onSelect: () => {
                                setValue(moveId(current(), id, index - 1));
                              },
                            },
                            {
                              label: t("blocks.moveDown"),
                              disabled: index === ids.length - 1,
                              onSelect: () => {
                                setValue(moveId(current(), id, index + 1));
                              },
                            },
                            {
                              label: t("blocks.remove"),
                              onSelect: () => {
                                remove(id);
                              },
                            },
                          ]}
                        />
                      ) : null}
                    </LeafRow>
                  </li>
                )}
              </SortableItem>
            ))}
          </ul>
        </SortableContext>
      </DndContext>
      {editable ? (
        <div className="flex flex-col items-start gap-1">
          <Button
            id={props.id}
            {...wiring}
            aria-disabled={atMax ? true : undefined}
            aria-describedby={
              [control["aria-describedby"], atMax ? maxId : null].filter(Boolean).join(" ") ||
              undefined
            }
            onClick={(event) => {
              if (!atMax) open(event.currentTarget);
            }}
          >
            {t("relation.add", { label: targetLabel })}
          </Button>
          {atMax ? (
            <p id={maxId} className="text-sm text-muted">
              {t("blocks.max", { max })}
            </p>
          ) : null}
        </div>
      ) : null}
      {picker}
    </div>
  );
}

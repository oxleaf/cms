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
import { GripVertical, MoreHorizontal, TriangleAlert } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { hasCapability } from "../../app/access";
import { AssetThumb } from "../../app/AssetThumb";
import { useUploadQueue } from "../../app/uploads";
import { UploadsPanel } from "../../app/UploadsPanel";
import { useData } from "../../data/context";
import { siteOf } from "../../data/schema";
import { useSession } from "../../data/session";
import type { UploadedAsset } from "../../data/upload";
import { pickLabel, t, useLanguage } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Menu } from "../../ui/Menu";
import { AltSlideOver } from "../asset/AltSlideOver";
import { AssetPicker } from "../asset/AssetPicker";
import { SortableItem, useReorderAnnouncements } from "../blocks/sortable";
import { useControlProps, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import { useFormState } from "../model";
import { toFormName } from "../paths";
import { assetSummaryOf, type AssetSummary } from "../refs";
import type { FieldProps } from "../registry";

/** `ids` with `id` moved to `index`. */
function moveId(ids: readonly string[], id: string, index: number): string[] {
  const rest = ids.filter((candidate) => candidate !== id);
  const at = Math.max(0, Math.min(index, rest.length));
  return [...rest.slice(0, at), id, ...rest.slice(at)];
}

function idsOf(value: unknown): string[] {
  return (
    Array.isArray(value)
      ? (value as unknown[])
      : value === null || value === undefined
        ? []
        : [value]
  ).filter((id): id is string => typeof id === "string");
}

/**
 * Asset: the chosen assets as cards from the form's reference store, picked through the asset
 * picker or uploaded straight into the root folder. A single field shows "Choose {label}" and
 * "Upload", or the card with its alt text on the form's site (or "No alt text for {site}" with
 * "Add alt text"), "Replace" and "Remove"; a multiple field lists cards to reorder with a counter
 * and "Add {label}". An asset that is gone shows "Missing item". Writes asset identifiers in list
 * order.
 */
export function AssetField(props: FieldProps) {
  useRenderProbe(props.name, "AssetField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const { form } = useFormContext();
  const data = useData();
  const session = useSession();
  const language = useLanguage();
  useFormState(form, (state) => state.refsVersion);
  const options = props.field.options;
  const multiple = options["multiple"] === true;
  const max = typeof options["max"] === "number" ? options["max"] : null;
  const accept = Array.isArray(options["accept"])
    ? (options["accept"] as unknown[]).filter((kind): kind is string => typeof kind === "string")
    : null;
  const label = pickLabel(props.field.label, language);
  const ids = idsOf(value);
  const current = () => idsOf(form.getValue(props.name));
  const [picking, setPicking] = useState(false);
  const [altFor, setAltFor] = useState<string | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const editable = !props.disabled;
  const atMax = multiple && max !== null && ids.length >= max;
  const siteName = siteOf(form.schema, form.site)?.site.name ?? form.site;
  const mayUpload = hasCapability(session, "assets.upload");
  const mayEditAsset = hasCapability(session, "assets.edit");

  const summaryOf = (id: string): AssetSummary | null | undefined => form.refs.assets.get(id);
  const nameOf = (id: string): string => {
    const summary = summaryOf(id);
    if (summary === null) return t("relation.missing");
    return typeof summary?.filename === "string" ? summary.filename : id;
  };

  // The field is found by its stable path when the assets arrive: an upload ends after the render
  // that started it, when an ancestor block may have moved or gone and the field's name holds the
  // indexes of an earlier moment. Assets for a field that is gone are dropped.
  const fieldPath = props.path;
  const take = (assets: readonly { id: string }[]) => {
    if (assets.length === 0) return;
    const name = toFormName(fieldPath, form.values);
    if (name === null) return;
    if (!multiple) {
      form.setValue(name, assets[0]?.id ?? null);
      return;
    }
    const list = idsOf(form.getValue(name));
    const room = max === null ? Infinity : Math.max(0, max - list.length);
    const added = assets
      .map((asset) => asset.id)
      .filter((id) => !list.includes(id))
      .slice(0, room);
    form.setValue(name, [...list, ...added]);
  };
  const remove = (id: string) => {
    setValue(multiple ? current().filter((candidate) => candidate !== id) : null);
  };

  const { queue, rows: uploads } = useUploadQueue({
    data,
    settings: form.schema.assets ?? null,
    accept,
    onUploaded: (asset: UploadedAsset) => {
      form.addRefs({ assets: { [asset.id]: assetSummaryOf(asset, form.site) } });
      take([asset]);
    },
  });

  const open = (element: HTMLElement | null) => {
    opener.current = element;
    setPicking(true);
  };

  const sensors = useSensors(
    useSensor(PointerSensor),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  const announcements = useReorderAnnouncements(ids, nameOf);
  const onDragEnd = (event: DragEndEvent) => {
    const { active, over } = event;
    if (over === null || active.id === over.id) return;
    const list = current();
    setValue(moveId(list, String(active.id), list.indexOf(String(over.id))));
  };

  const wiring = {
    "aria-describedby": control["aria-describedby"],
    "aria-invalid": control["aria-invalid"],
    // `aria-required` belongs to inputs, not to the buttons this field's control is made of: the
    // description, which starts with "Required" on a required field (`Field`), says it instead.
    onBlur: () => {
      control.onBlur();
    },
  };

  const uploadButton =
    editable && mayUpload ? (
      <>
        <Button
          onClick={() => {
            fileInput.current?.click();
          }}
        >
          {t("assets.upload")}
        </Button>
        <input
          ref={fileInput}
          type="file"
          multiple={multiple}
          hidden
          onChange={(event) => {
            const files = [...(event.target.files ?? [])];
            if (files.length > 0) queue.add(files, "");
            event.target.value = "";
          }}
        />
      </>
    ) : null;

  /** A card's thumbnail, file name and alt text line; "Missing item" for an asset that is gone. */
  const cardBody = (id: string): ReactNode => {
    const summary = summaryOf(id);
    if (summary === null) {
      return <span className="text-base text-text">{t("relation.missing")}</span>;
    }
    const filename = nameOf(id);
    const alt = typeof summary?.alt === "string" ? summary.alt : "";
    return (
      <>
        <AssetThumb
          url={summary?.thumbnail_url}
          alt={alt === "" ? filename : alt}
          kind={summary?.kind}
          className="size-14 shrink-0 rounded-sm"
        />
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-base text-text">{filename}</span>
          {summary?.kind !== "image" ? null : alt !== "" ? (
            <span className="truncate text-sm text-muted">{alt}</span>
          ) : (
            <span className="flex items-center gap-1 text-sm text-warning">
              <Icon icon={TriangleAlert} name="warning" />
              {t("asset.noAlt", { site: siteName })}
            </span>
          )}
        </span>
      </>
    );
  };
  const addAltButton = (id: string) => {
    const summary = summaryOf(id);
    if (
      summary === null ||
      summary?.kind !== "image" ||
      (typeof summary.alt === "string" && summary.alt !== "") ||
      !mayEditAsset
    ) {
      return null;
    }
    return (
      <Button
        variant="ghost"
        onClick={() => {
          setAltFor(id);
        }}
      >
        {t("asset.addAlt")}
      </Button>
    );
  };

  const extras = (
    <>
      {uploads.length > 0 ? <UploadsPanel queue={queue} rows={uploads} /> : null}
      <AssetPicker
        open={picking}
        onClose={() => {
          setPicking(false);
        }}
        title={t("relation.choose", { label })}
        site={form.site}
        accept={accept}
        multiple={multiple}
        capacity={multiple && max !== null ? Math.max(0, max - ids.length) : null}
        onPick={(assets) => {
          form.addRefs({
            assets: Object.fromEntries(
              assets.map((asset) => [asset.id, assetSummaryOf(asset, form.site)]),
            ),
          });
          take(assets);
        }}
        finalFocus={() => document.getElementById(props.id) ?? opener.current}
      />
      <AltSlideOver
        asset={altFor}
        title={altFor === null ? "" : nameOf(altFor)}
        onClose={() => {
          setAltFor(null);
        }}
        onSaved={(asset) => {
          form.addRefs({ assets: { [asset.id]: assetSummaryOf(asset, form.site) } });
          form.assetUpdated(asset.id);
        }}
      />
    </>
  );

  if (!multiple) {
    const id = ids[0];
    return (
      <div className="flex flex-col gap-2">
        {id === undefined ? (
          editable ? (
            <div className="flex gap-2">
              <Button
                id={props.id}
                {...wiring}
                onClick={(event) => {
                  open(event.currentTarget);
                }}
              >
                {t("relation.choose", { label })}
              </Button>
              {uploadButton}
            </div>
          ) : (
            <p id={props.id} tabIndex={-1} className="text-base text-muted">
              {t("field.noValue")}
            </p>
          )
        ) : (
          <div className="flex flex-wrap items-center gap-3 rounded-md border border-border-default px-3 py-2">
            {cardBody(id)}
            {editable ? (
              <span className="flex flex-wrap items-center gap-1">
                {addAltButton(id)}
                <Button
                  id={props.id}
                  variant="ghost"
                  {...wiring}
                  onClick={(event) => {
                    open(event.currentTarget);
                  }}
                >
                  {t("asset.replace")}
                </Button>
                <Button
                  variant="ghost"
                  onClick={() => {
                    remove(id);
                  }}
                >
                  {t("blocks.remove")}
                </Button>
              </span>
            ) : null}
          </div>
        )}
        {extras}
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
                        aria-label={t("field.reorder", { label: nameOf(id) })}
                        className="inline-flex size-7 cursor-grab items-center justify-center rounded-sm text-muted hover:bg-surface-sunken"
                      >
                        <Icon icon={GripVertical} name="grip-vertical" />
                      </button>
                    )}
                    {cardBody(id)}
                    {editable ? (
                      <Menu
                        label={t("field.actionsFor", { label: nameOf(id) })}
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
                  </li>
                )}
              </SortableItem>
            ))}
          </ul>
        </SortableContext>
      </DndContext>
      {editable ? (
        <div className="flex flex-col items-start gap-1">
          <div className="flex gap-2">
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
              {t("relation.add", { label })}
            </Button>
            {atMax ? null : uploadButton}
          </div>
          {atMax ? (
            <p id={maxId} className="text-sm text-muted">
              {t("blocks.max", { max })}
            </p>
          ) : null}
        </div>
      ) : null}
      {extras}
    </div>
  );
}

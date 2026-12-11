import { lazy, Suspense, useMemo, useRef, useState } from "react";
import { pickLabel, t, useLanguage } from "../../i18n";
import { AssetPicker } from "../asset/AssetPicker";
import { assetSummaryOf } from "../refs";
import type { ImageThumbnail } from "../../richtext/extensions";
import { hasUnsupportedContent, profileOf, richTextCatalog } from "../../richtext/profile";
import { richTextPlain } from "../blocks/summary";
import { useControlProps, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import { toFormName } from "../paths";
import type { FieldProps } from "../registry";
import { richTextReferences } from "../validation/richtext";

const RichTextEditor = lazy(() => import("../../richtext/RichTextEditor"));

/** The document's text, read only, one paragraph per text block. */
function PlainText({ value }: { value: unknown }) {
  return richTextPlain(value)
    .split("\n")
    .map((text, index) => (
      // Paragraphs have no identity of their own; their order is their identity.
      <p key={`${String(index)}-${text}`}>{text}</p>
    ));
}

/**
 * Rich text: a Tiptap editor configured from the field's profile, with its toolbar. Until the
 * editor's chunk loads the field shows a skeleton; the form is usable meanwhile because the value
 * does not depend on the editor. A document holding content the profile no longer allows, or one
 * the editor cannot hold, is shown read only, and its value stays exactly as loaded.
 */
export function RichTextField(props: FieldProps) {
  useRenderProbe(props.name, "RichTextField");
  const { value } = useFieldValue(props);
  const control = useControlProps(props);
  const { form } = useFormContext();
  const language = useLanguage();
  const profile = useMemo(() => profileOf(props.field), [props.field]);
  const { markOrder, schemes } = useMemo(() => richTextCatalog(form.schema), [form.schema]);
  // "Image" opens the asset picker for images; the editor waits for the chosen asset.
  const [picking, setPicking] = useState(false);
  // The document the editor could not hold; a value replaced from outside gets a new editor.
  const [unfit, setUnfit] = useState<{ doc: unknown } | null>(null);
  const answer = useRef<((asset: string | null) => void) | null>(null);
  const settle = (asset: string | null) => {
    answer.current?.(asset);
    answer.current = null;
    setPicking(false);
  };
  // Stable while the form is, so the editor is not built again; it reads the store when called,
  // and its image nodes draw again whenever the store gains summaries (`refsVersion`).
  const imageThumbnail = useMemo<ImageThumbnail>(
    () => ({
      of: (asset) => {
        const summary = form.refs.assets.get(asset);
        const src = typeof summary?.thumbnail_url === "string" ? summary.thumbnail_url : null;
        const alt = typeof summary?.alt === "string" ? summary.alt : "";
        return { src, alt: alt === "" ? (summary?.filename ?? "") : alt };
      },
      subscribe: (listener) => {
        let seen = form.getState().refsVersion;
        return form.subscribe(() => {
          const version = form.getState().refsVersion;
          if (version === seen) return;
          seen = version;
          listener();
        });
      },
    }),
    [form],
  );

  if ((unfit !== null && unfit.doc === value) || hasUnsupportedContent(value, profile)) {
    return (
      <div
        id={props.id}
        tabIndex={-1}
        className="flex flex-col gap-2 rounded-md border border-border-default px-3 py-2 text-base text-text"
      >
        <p className="text-sm text-muted">{t("richtext.unsupported")}</p>
        <PlainText value={value} />
      </div>
    );
  }

  // The editor writes in the next animation frame and when it goes away, after the render that
  // scheduled it: the field is found by its stable path then, and a document for a field that is
  // gone (its block removed by a newer version) is dropped.
  const fieldPath = props.path;
  const onChange = (doc: unknown) => {
    const name = toFormName(fieldPath, form.values);
    if (name === null) return;
    form.setValue(name, doc);
    // A reference the form has no summary for is looked up: an internal link just set, or an image
    // pasted from another leaf's editor.
    const found = richTextReferences(doc);
    if (
      found.leaves.some((leaf) => !form.refs.leaves.has(leaf)) ||
      found.assets.some((asset) => !form.refs.assets.has(asset))
    ) {
      void form.resolveRefs();
    }
  };

  return (
    <Suspense
      fallback={
        <div
          aria-busy="true"
          className="h-40 animate-pulse rounded-md border border-border-default bg-surface-sunken"
        />
      }
    >
      <RichTextEditor
        id={props.id}
        label={pickLabel(props.field.label, language)}
        describedBy={control["aria-describedby"]}
        invalid={control["aria-invalid"] === true}
        required={control["aria-required"] === true}
        disabled={control.disabled}
        profile={profile}
        markOrder={markOrder}
        schemes={schemes}
        value={value}
        onChange={onChange}
        onContentError={(doc) => {
          setUnfit({ doc });
        }}
        onBlur={() => {
          control.onBlur();
        }}
        registerFlush={form.beforeSave}
        onPickImage={() =>
          new Promise<string | null>((resolve) => {
            answer.current = resolve;
            setPicking(true);
          })
        }
        imageThumbnail={imageThumbnail}
      />
      <AssetPicker
        open={picking}
        onClose={() => {
          settle(null);
        }}
        title={t("relation.choose", { label: t("richtext.image") })}
        site={form.site}
        accept={["image"]}
        multiple={false}
        capacity={null}
        onPick={(assets) => {
          const asset = assets[0];
          if (asset === undefined) return;
          form.addRefs({ assets: { [asset.id]: assetSummaryOf(asset, form.site) } });
          settle(asset.id);
        }}
      />
    </Suspense>
  );
}

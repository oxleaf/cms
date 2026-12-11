import { useEffect, useId, useRef, useState, type SubmitEvent } from "react";
import { hasCapability } from "../../app/access";
import { folderOptions } from "../../app/AssetDialogs";
import { foldersOf, type FolderRow } from "../../app/FolderTree";
import { useData } from "../../data/context";
import { useSchema, type SchemaDescription } from "../../data/schema";
import { useSession } from "../../data/session";
import { t, tMessage } from "../../i18n";
import { formatTime } from "../../i18n/format";
import { actorName } from "../../state/conflict";
import { FieldList } from "../../state/ConflictDialogs";
import { AlertDialog } from "../../ui/AlertDialog";
import { Button } from "../../ui/Button";
import { Combobox } from "../../ui/Combobox";
import { useToasts } from "../../ui/Toast";
import { INPUT } from "../fields/styles";
import { messageArgs } from "../messages";
import { ALT_PREFIX, splitFilename, useAssetFormState, type AssetForm } from "./model";

/** The folders of the library, read once. */
export function useFolders(): readonly FolderRow[] {
  const data = useData();
  const [folders, setFolders] = useState<readonly FolderRow[]>([]);
  useEffect(() => {
    let active = true;
    data
      .read("folder_list", {})
      .then((out) => {
        if (active) setFolders(foldersOf(out));
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [data]);
  return folders;
}

/** The sites of `handles` in the schema's order, each with the label "{site} ({group})". */
export function siteLabels(
  schema: SchemaDescription | null,
  handles: readonly string[],
): { site: string; label: string }[] {
  if (schema === null) return handles.map((site) => ({ site, label: site }));
  const out: { site: string; label: string }[] = [];
  for (const group of schema.site_groups) {
    for (const site of group.sites) {
      if (handles.includes(site.handle)) {
        out.push({ site: site.handle, label: `${site.name} (${group.name})` });
      }
    }
  }
  return out;
}

/** The label of a key of the asset form in the conflict dialog. */
export function assetFieldLabel(key: string, schema: SchemaDescription | null): string {
  if (key.startsWith(ALT_PREFIX)) {
    const site = key.slice(ALT_PREFIX.length);
    return t("asset.altFor", { site: siteLabels(schema, [site])[0]?.label ?? site });
  }
  switch (key) {
    case "filename":
      return t("assets.col.filename");
    case "folder":
      return t("assets.col.folder");
    case "credit":
      return t("asset.credit");
    case "focal_point":
      return t("asset.focalPoint");
    default:
      return key;
  }
}

/**
 * The form of an asset: "Filename" (the extension shown, not editable), "Folder", the fieldset
 * "Alt text" with one input per site the user may view (read only where the user may not write
 * it), "Credit" and "Save". The focal point is edited beside it on the asset detail.
 */
export function AssetMetaForm({ form, idPrefix }: { form: AssetForm; idPrefix?: string }) {
  const schema = useSchema();
  const session = useSession();
  const folders = useFolders();
  const generated = useId();
  const id = idPrefix ?? generated;
  const values = useAssetFormState(form, (state) => state.values);
  const problems = useAssetFormState(form, (state) => state.problems);
  const saving = useAssetFormState(form, (state) => state.save === "saving");
  const asset = form.asset();
  const mayEdit = hasCapability(session, "assets.edit");
  const { extension } = splitFilename(asset.filename);
  const problemText = (path: string): string | null => {
    const problem = problems[path];
    return problem === undefined
      ? null
      : tMessage(problem.key, messageArgs(problem.key, problem.args, schema));
  };
  const options = folderOptions(folders);
  const folderValue = options.find((option) => option.value === values.folder) ?? {
    value: values.folder,
    label: values.folder,
  };
  const sites = siteLabels(schema, Object.keys(values.alt));

  const onSubmit = (event: SubmitEvent) => {
    event.preventDefault();
    void form.save();
  };

  const error = (path: string, describedId: string) => {
    const text = problemText(path);
    return text === null ? null : (
      <p id={describedId} className="text-sm text-danger">
        {text}
      </p>
    );
  };

  return (
    <>
      <form className="flex flex-col gap-4" onSubmit={onSubmit} noValidate>
        <div className="flex flex-col gap-1">
          <label htmlFor={`${id}-filename`} className="text-base font-medium text-text">
            {t("assets.col.filename")}
          </label>
          <div className="flex items-center gap-1">
            <input
              id={`${id}-filename`}
              value={values.filename}
              readOnly={!mayEdit}
              aria-invalid={problemText("filename") === null ? undefined : true}
              aria-describedby={
                problemText("filename") === null ? undefined : `${id}-filename-error`
              }
              onChange={(event) => {
                form.set("filename", event.target.value);
              }}
              className={INPUT}
            />
            {extension === "" ? null : (
              <span className="text-base text-muted">{`.${extension}`}</span>
            )}
          </div>
          {error("filename", `${id}-filename-error`)}
        </div>

        {mayEdit ? (
          <Combobox
            label={t("assets.col.folder")}
            options={options}
            value={folderValue}
            onValueChange={(next) => {
              if (next !== null) form.set("folder", next.value);
            }}
          />
        ) : null}

        <fieldset className="flex flex-col gap-3">
          <legend className="mb-1 text-base font-semibold text-text">{t("asset.altText")}</legend>
          {sites.map(({ site, label }) => {
            const editable = mayEdit && asset.editable_meta_sites.includes(site);
            const value = values.alt[site] ?? "";
            const missing = asset.kind === "image" && value === "";
            const path = `meta.${site}.alt`;
            const described = [
              missing ? `${id}-alt-${site}-help` : null,
              problemText(path) === null ? null : `${id}-alt-${site}-error`,
            ]
              .filter(Boolean)
              .join(" ");
            return (
              <div key={site} className="flex flex-col gap-1">
                <label htmlFor={`${id}-alt-${site}`} className="text-base font-medium text-text">
                  {label}
                </label>
                <input
                  id={`${id}-alt-${site}`}
                  value={value}
                  readOnly={!editable}
                  aria-describedby={described === "" ? undefined : described}
                  aria-invalid={problemText(path) === null ? undefined : true}
                  onChange={(event) => {
                    form.setAlt(site, event.target.value);
                  }}
                  className={INPUT}
                />
                {missing ? (
                  <p id={`${id}-alt-${site}-help`} className="text-sm text-muted">
                    {t("asset.altMissing")}
                  </p>
                ) : null}
                {error(path, `${id}-alt-${site}-error`)}
              </div>
            );
          })}
        </fieldset>

        <div className="flex flex-col gap-1">
          <label htmlFor={`${id}-credit`} className="text-base font-medium text-text">
            {t("asset.credit")}
          </label>
          <input
            id={`${id}-credit`}
            value={values.credit}
            readOnly={!mayEdit}
            aria-invalid={problemText("credit") === null ? undefined : true}
            aria-describedby={problemText("credit") === null ? undefined : `${id}-credit-error`}
            onChange={(event) => {
              form.set("credit", event.target.value);
            }}
            className={INPUT}
          />
          {error("credit", `${id}-credit-error`)}
        </div>

        <div>
          <Button type="submit" variant="primary" busy={saving}>
            {t("leaf.save")}
          </Button>
        </div>
      </form>
      <AssetConflictDialog form={form} />
    </>
  );
}

/**
 * The conflict dialog of an asset form ("This item changed while you were editing"): the lists
 * "Changed by both of you" and "Changed only by {actor}", "Merge changes", "Overwrite with mine",
 * "Discard mine" and "Cancel".
 */
export function AssetConflictDialog({ form }: { form: AssetForm }) {
  const schema = useSchema();
  const toasts = useToasts();
  const conflict = useAssetFormState(form, (state) => state.conflict);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const actor = conflict === null ? "" : actorName(conflict.actor);
  const time = conflict?.at === null || conflict === null ? "" : formatTime(conflict.at);
  const label = (key: string) => assetFieldLabel(key, schema);
  return (
    <AlertDialog
      open={conflict !== null}
      onOpenChange={(open) => {
        if (!open) form.cancel();
      }}
      title={t("conflict.title")}
      description={t("conflict.text", { actor, time })}
      initialFocus={cancelRef}
      body={
        conflict === null ? undefined : (
          <div className="flex flex-col gap-3">
            <FieldList
              id="asset-conflict-both"
              title={t("conflict.both")}
              keys={conflict.view.both}
              label={label}
            />
            <FieldList
              id="asset-conflict-theirs"
              title={t("conflict.onlyTheirs", { actor })}
              keys={conflict.view.onlyTheirs}
              label={label}
            />
          </div>
        )
      }
    >
      <Button
        variant="primary"
        onClick={() => {
          form.merge();
          toasts.success(t("conflict.merged"));
        }}
      >
        {t("conflict.merge")}
      </Button>
      <Button
        onClick={() => {
          void form.overwrite();
        }}
      >
        {t("conflict.overwrite")}
      </Button>
      <Button
        variant="danger"
        onClick={() => {
          form.discard();
        }}
      >
        {t("conflict.discard")}
      </Button>
      <Button
        ref={cancelRef}
        variant="ghost"
        onClick={() => {
          form.cancel();
        }}
      >
        {t("common.cancel")}
      </Button>
    </AlertDialog>
  );
}

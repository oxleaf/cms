import { useState } from "react";
import { blockOf, type FieldDescription } from "../../data/schema";
import { pickLabel, t, useLanguage } from "../../i18n";
import { collapseKey, isCollapsed, readCollapse, writeCollapse } from "../blocks/collapse";
import { ItemCard } from "../blocks/ItemCard";
import { blockSummary } from "../blocks/summary";
import { Field, useFieldValue, useFormContext, useRenderProbe } from "../Field";
import { childPath, formatFieldPath } from "../paths";
import type { FieldProps } from "../registry";
import type { StoredBlock } from "../types";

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

/**
 * Blocks: each block as a collapsible card with its fields. A block's collapse state is kept per
 * leaf, site and field on this device; a field of more than ten blocks starts collapsed.
 */
export function BlocksField(props: FieldProps) {
  useRenderProbe(props.name, "BlocksField");
  const { value } = useFieldValue(props);
  const { form, leaf } = useFormContext();
  const language = useLanguage();
  const blocks = blocksOf(value);
  const key = collapseKey(leaf ?? "new", form.site, formatFieldPath(props.path));
  const [collapse, setCollapse] = useState(() => readCollapse(key));
  const max = props.field.options["max"];
  return (
    <div id={props.id} tabIndex={-1} className="flex flex-col gap-2">
      <p className="text-sm text-muted">
        {typeof max === "number"
          ? t("blocks.count", { count: blocks.length, max })
          : t("blocks.countPlain", { count: blocks.length })}
      </p>
      {blocks.map((block, index) => {
        const description = blockOf(form.schema, block["_type"]);
        const label =
          description === null ? block["_type"] : pickLabel(description.label, language);
        const path = childPath(props.path, { uid: block["_uid"] });
        const collapsed = isCollapsed(collapse, block["_uid"], blocks.length);
        return (
          <ItemCard
            key={block["_uid"]}
            label={label}
            summary={blockSummary(block, form.schema, form.refs)}
            path={path}
            collapsed={collapsed}
            onToggle={() => {
              setCollapse(writeCollapse(key, block["_uid"], !collapsed));
            }}
            actions={[]}
          >
            {(description?.fields ?? []).map((field: FieldDescription) => (
              <Field
                key={field.handle}
                field={field}
                name={`${props.name}[${String(index)}].${field.handle}`}
                path={childPath(path, { field: field.handle })}
              />
            ))}
          </ItemCard>
        );
      })}
    </div>
  );
}

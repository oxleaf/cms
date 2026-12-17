// A leaf slot on the edit screen of a leaf: an extension's resource filtered by the leaf, as a tab
// or as a section of the Details aside (a slot of kind `card`). Its rows are read through the admin's read endpoint when it shows,
// with the index's read input; its search, sort and page live in its own state, a failed read
// shows its error with "Try again", and its controls never touch the leaf's form.

import { useId, useState } from "react";
import { useSchema } from "../data/schema";
import { useSession } from "../data/session";
import { t } from "../i18n";
import { resourceOf, useDescription } from "./context";
import { ResourceTable } from "./nodes/ResourceTable";
import type { RefScope } from "./refs";
import { tableInput, useTableRows } from "./rows";
import { textOf } from "./texts";
import type { SlotJson } from "./types";

/** One slot of the edit screen of `leaf` on `site`. */
export default function LeafSlot({
  slot,
  leaf,
  site,
}: {
  slot: SlotJson;
  leaf: string;
  site: string;
}) {
  const schema = useSchema();
  const session = useSession();
  const resource = resourceOf(useDescription(), slot.resource);
  const headingId = useId();
  const [query, setQuery] = useState<Record<string, string>>({});
  const card = slot.kind === "card";
  const { leaf_input: leafInput, site_input: siteInput, limit } = slot;
  const fixed: Record<string, unknown> = { [leafInput]: leaf };
  if (siteInput !== null) fixed[siteInput] = site;
  const table =
    resource === null
      ? null
      : card
        ? { ...resource.index, search: null, filters: [] }
        : resource.index;
  const base: RefScope = {
    user: session?.user.id ?? null,
    site,
    slot: { leaf, site, fixed },
  };
  // The index's read input for the slot's own query, with the leaf (and site) of the edit screen.
  let input: Record<string, unknown> | null = null;
  if (resource !== null && table !== null) {
    input = { ...tableInput(table, resource, base, query), ...fixed };
    if (card) input["per_page"] = limit;
  }
  const read = useTableRows(resource?.index.read ?? "", input);

  if (resource === null || table === null) return null;
  const rows = read.rows;
  const scope: RefScope = {
    ...base,
    data: { rows },
    slot: {
      leaf,
      site,
      fixed,
      reload: () => {
        read.reload();
        return Promise.resolve();
      },
    },
  };
  const body = (
    <ResourceTable
      table={table}
      resource={resource}
      rows={card && rows !== null ? { items: rows.items } : rows}
      scope={scope}
      query={query}
      options={null}
      heading={() => document.getElementById(headingId)}
      idBase={`slot-${slot.handle}`}
      onQuery={setQuery}
      reload={read.reload}
      failure={read.failure === null ? null : { error: read.failure, retry: read.reload }}
    />
  );
  if (!card) return body;
  const textScope = { ...scope, resource, schema };
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-3 border-b border-border-default px-6 pt-5 pb-[22px]"
    >
      <h2 id={headingId} tabIndex={-1} className="text-sm font-medium text-muted">
        {textOf(slot.label, textScope)}
      </h2>
      {body}
      {rows?.total === undefined ? null : (
        <p className="text-sm text-muted">
          {t("resource.slot.count", {
            n: rows.total,
            singular: textOf(resource.singular, textScope),
            plural: textOf(resource.label, textScope),
          })}
        </p>
      )}
    </section>
  );
}

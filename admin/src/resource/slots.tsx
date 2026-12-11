// A leaf slot on the edit screen of a leaf: an extension's resource filtered by the leaf, as a tab
// or as a card of the aside. Its rows are read through the admin's read endpoint when it shows;
// its search, sort and page live in its own state, and its controls never touch the leaf's form.

import { useEffect, useId, useState } from "react";
import { useData } from "../data/context";
import { useSchema } from "../data/schema";
import { useSession } from "../data/session";
import { t } from "../i18n";
import { resourceOf, useDescription } from "./context";
import { ResourceTable } from "./nodes/ResourceTable";
import type { RefScope } from "./refs";
import { textOf } from "./texts";
import type { Rows, SlotJson } from "./types";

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
  const data = useData();
  const schema = useSchema();
  const session = useSession();
  const resource = resourceOf(useDescription(), slot.resource);
  const headingId = useId();
  const [rows, setRows] = useState<Rows | null>(null);
  // The slot's query and a count of reloads: a change of either reads the rows again.
  const [request, setRequest] = useState<{ query: Record<string, string>; n: number }>({
    query: {},
    n: 0,
  });
  const card = slot.kind === "card";
  const read = resource?.index.read ?? null;
  const { leaf_input: leafInput, site_input: siteInput, limit } = slot;
  const fixed: Record<string, unknown> = { [leafInput]: leaf };
  if (siteInput !== null) fixed[siteInput] = site;

  useEffect(() => {
    if (read === null) return undefined;
    let current = true;
    const input: Record<string, unknown> = { [leafInput]: leaf, page: 1 };
    if (siteInput !== null) input[siteInput] = site;
    for (const [key, value] of Object.entries(request.query)) {
      input[key] = key === "page" ? Number(value) : value;
    }
    if (card) input["per_page"] = limit;
    data.readByName(read, input).then(
      (output) => {
        if (current) setRows(output as Rows);
      },
      () => {
        if (current) setRows({ items: [] });
      },
    );
    return () => {
      current = false;
    };
  }, [data, read, leafInput, siteInput, leaf, site, card, limit, request]);

  if (resource === null) return null;
  const scope: RefScope = {
    user: session?.user.id ?? null,
    site,
    data: { rows },
    slot: {
      leaf,
      site,
      fixed,
      reload: () => {
        setRequest((previous) => ({ ...previous, n: previous.n + 1 }));
        return Promise.resolve();
      },
    },
  };
  const table = card ? { ...resource.index, search: null, filters: [] } : resource.index;
  const body = (
    <ResourceTable
      table={table}
      resource={resource}
      rows={card && rows !== null ? { items: rows.items } : rows}
      scope={scope}
      query={request.query}
      options={null}
      heading={() => document.getElementById(headingId)}
      idBase={`slot-${slot.handle}`}
      onQuery={(next) => {
        setRequest((previous) => ({ query: next, n: previous.n }));
      }}
    />
  );
  if (!card) return body;
  const textScope = { ...scope, resource, schema };
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-3 rounded-lg border border-border-default bg-surface p-4"
    >
      <h2 id={headingId} tabIndex={-1} className="text-base font-medium">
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

// The rows of a table the browser reads itself through R3: a leaf slot's and a related table's
// after its query changed. Their read input is built as the screen loader builds an index's
// (admin-resources.md 5.3 step 2), so the same filter reaches the read in the same type.

import { useEffect, useMemo, useState } from "react";
import { useData } from "../data/context";
import { resolveInput, type RefScope } from "./refs";
import type { ResourceJson, Rows, TableJson } from "./types";

/** A query value in the type of the filter's read input: a boolean, an integer, else the text. */
function typed(type: string, value: string): unknown {
  if (type === "boolean" && (value === "true" || value === "false")) return value === "true";
  if (type === "integer" && /^-?\d+$/.test(value)) return Number(value);
  return value;
}

/**
 * The read input of a table for a query: its fixed input, the current site of a `site` resource,
 * `q` when it has search, `page` as a number, `sort` when it is one of its sort keys (else the
 * default sort), and each filter's value in the type of its read input.
 */
export function tableInput(
  table: TableJson,
  resource: ResourceJson,
  scope: RefScope,
  query: Readonly<Record<string, string>>,
): Record<string, unknown> {
  const input = resolveInput(table.input, scope);
  if (resource.scope === "site" && typeof scope.site === "string") input["site"] = scope.site;
  const { q, page, sort } = query;
  if (table.search !== null && q !== undefined) input["q"] = q;
  if (page !== undefined) input["page"] = /^\d+$/.test(page) ? Number(page) : page;
  if (table.sort !== null) {
    const known = sort !== undefined && table.sort.keys.includes(sort.replace(/^-/, ""));
    input["sort"] = known ? sort : table.sort.default;
  }
  for (const filter of table.filters) {
    const value = query[filter.key];
    if (value !== undefined && value !== "") input[filter.input] = typed(filter.type, value);
  }
  return input;
}

/** The rows of the last read, or why it failed. */
export interface TableRows {
  rows: Rows | null;
  /** The error of the last read; `null` after a successful one. */
  failure: unknown;
  /** Reads again with the same input. */
  reload: () => void;
}

/**
 * Reads `read` with `input` whenever the input changes or `reload` runs; `null` reads nothing.
 * Only the newest read's answer is kept.
 */
export function useTableRows(
  read: string,
  input: Readonly<Record<string, unknown>> | null,
): TableRows {
  const data = useData();
  const [answer, setAnswer] = useState<{ rows: Rows | null; failure: unknown }>({
    rows: null,
    failure: null,
  });
  const [reloads, setReloads] = useState(0);
  const key = input === null ? null : JSON.stringify(input);
  // A new request for a new input and for each reload.
  const request = useMemo(() => (key === null ? null : { key, reloads }), [key, reloads]);
  useEffect(() => {
    if (request === null) return undefined;
    let current = true;
    data.readByName(read, JSON.parse(request.key) as Record<string, unknown>).then(
      (output) => {
        if (current) setAnswer({ rows: output as Rows, failure: null });
      },
      (error: unknown) => {
        if (current) setAnswer({ rows: null, failure: error ?? new Error("read failed") });
      },
    );
    return () => {
      current = false;
    };
  }, [data, read, request]);
  return {
    ...answer,
    reload: () => {
      setReloads((count) => count + 1);
    },
  };
}

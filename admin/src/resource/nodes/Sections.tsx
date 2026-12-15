// The sections of a detail: fields, a checklist, a list of labels, a table of an array member, a
// related table over another read, and an inline form.

import { useId, useState } from "react";
import { useAdminRouter } from "../../app/adminRouter";
import { useSchema } from "../../data/schema";
import { Table, Td, Th } from "../../ui/Table";
import { useToasts } from "../../ui/Toast";
import { useDescription } from "../context";
import { showActionError } from "../errors";
import { memberAt, type RefScope } from "../refs";
import { tableInput, useTableRows } from "../rows";
import { labelText, textOf } from "../texts";
import type { ResourceJson, Rows, SectionJson, TableJson } from "../types";
import { CellValue, UnsupportedNode } from "./Cell";
import { ResourceForm } from "./ResourceForm";
import { ResourceTable } from "./ResourceTable";

/**
 * A related table: its rows from the screen's data until its search, sort, page or a filter changes
 * or a row went; then read with the index's read input of its own query (rows.ts).
 */
function RelatedTable({
  name,
  table,
  resource,
  scope,
  heading,
}: {
  name: string;
  table: TableJson;
  resource: ResourceJson;
  scope: RefScope;
  heading: () => HTMLElement | null;
}) {
  // `null` until the table reads its rows itself.
  const [query, setQuery] = useState<Record<string, string> | null>(null);
  const loaded = memberAt(scope.data, `related.${name}`) as Rows | null;
  const read = useTableRows(
    table.read,
    query === null ? null : tableInput(table, resource, scope, query),
  );
  const reload = () => {
    setQuery((current) => current ?? {});
    read.reload();
  };
  return (
    <ResourceTable
      table={table}
      resource={resource}
      rows={query === null ? loaded : (read.rows ?? loaded)}
      scope={scope}
      query={query ?? {}}
      options={null}
      heading={heading}
      idBase={`related-${name}`}
      onQuery={setQuery}
      reload={reload}
      failure={
        query === null || read.failure === null ? null : { error: read.failure, retry: reload }
      }
    />
  );
}

/** One section of a detail. */
export function DetailSection({
  section,
  resource,
  scope,
  recordId,
  detailRead,
  heading,
}: {
  section: SectionJson;
  resource: ResourceJson;
  scope: RefScope;
  recordId: string;
  detailRead: { read: string; keyInput: string } | null;
  heading: () => HTMLElement | null;
}) {
  const schema = useSchema();
  const description = useDescription();
  const router = useAdminRouter();
  const toasts = useToasts();
  const headingId = useId();
  const textScope = { ...scope, resource, schema };
  const record = scope.record;
  switch (section.kind) {
    case "fields": {
      if (!("columns" in section) || !("heading" in section)) return <UnsupportedNode />;
      return (
        <section className="flex flex-col gap-2">
          {section.heading === null ? null : (
            <h2 className="font-medium">{textOf(section.heading, textScope)}</h2>
          )}
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2">
            {section.columns.map((column, index) => (
              <div key={index} className="contents">
                <dt className="text-muted">{textOf(column.header, textScope)}</dt>
                <dd>
                  <CellValue column={column} row={record} scope={scope} resource={resource} />
                </dd>
              </div>
            ))}
          </dl>
        </section>
      );
    }
    case "checklist": {
      if (!("rows" in section)) return <UnsupportedNode />;
      const held = memberAt(record, section.member);
      const values = Array.isArray(held) ? held.map(String) : [];
      return (
        <Table caption={textOf(section.heading, textScope)} rows="resource">
          <tbody>
            {section.rows.map(([value, label]) => (
              <tr key={value}>
                <Th scope="row">{textOf(label, textScope)}</Th>
                <Td>{textOf(values.includes(value) ? section.yes : section.no, textScope)}</Td>
              </tr>
            ))}
          </tbody>
        </Table>
      );
    }
    case "list": {
      if (!("source" in section) || !("member" in section)) return <UnsupportedNode />;
      const items = memberAt(record, section.member);
      return (
        <section className="flex flex-col gap-2">
          <h2 id={headingId} className="font-medium">
            {textOf(section.heading, textScope)}
          </h2>
          <ul aria-labelledby={headingId}>
            {(Array.isArray(items) ? (items as unknown[]) : []).map((item, index) => (
              <li key={index}>{labelText(section.source, item, description, schema)}</li>
            ))}
          </ul>
        </section>
      );
    }
    case "table": {
      if (!("columns" in section) || !("member" in section) || !("heading" in section)) {
        return <UnsupportedNode />;
      }
      const items = memberAt(record, section.member);
      return (
        <Table caption={textOf(section.heading, textScope)} rows="resource">
          <thead>
            <tr>
              {section.columns.map((column, index) => (
                <Th key={index}>{textOf(column.header, textScope)}</Th>
              ))}
            </tr>
          </thead>
          <tbody>
            {(Array.isArray(items) ? (items as unknown[]) : []).map((item, index) => (
              <tr key={index}>
                {section.columns.map((column, columnIndex) => (
                  <Td key={columnIndex}>
                    <CellValue column={column} row={item} scope={scope} resource={resource} />
                  </Td>
                ))}
              </tr>
            ))}
          </tbody>
        </Table>
      );
    }
    case "related": {
      if (!("table" in section) || !("name" in section)) return <UnsupportedNode />;
      return (
        <section className="flex flex-col gap-2">
          {section.heading === null ? null : (
            <h2 className="font-medium">{textOf(section.heading, textScope)}</h2>
          )}
          <RelatedTable
            name={section.name}
            table={section.table}
            resource={resource}
            scope={scope}
            heading={heading}
          />
        </section>
      );
    }
    case "form": {
      if (!("form" in section)) return <UnsupportedNode />;
      const form = section.form;
      const input: Record<string, unknown> =
        detailRead === null ? {} : { [detailRead.keyInput]: recordId };
      return (
        <ResourceForm
          form={form}
          resource={resource}
          scope={scope}
          input={input}
          record={record}
          source={detailRead === null ? null : { ...detailRead, id: recordId }}
          idPrefix={`section-${form.action}-`}
          guardTitle={textOf(resource.singular, textScope)}
          onDone={async (output, sent) => {
            if (form.success.toast !== null) {
              toasts.success(textOf(form.success.toast, { ...textScope, input: sent, output }));
            }
            await router.reload();
          }}
          onError={(error) => {
            showActionError(error, form.errors, toasts, textScope);
          }}
        />
      );
    }
    default:
      return <UnsupportedNode />;
  }
}

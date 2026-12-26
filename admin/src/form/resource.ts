// The form of an admin resource: the leaf form's model over a content type of its own, made of the
// field descriptions of the resource form, so each field renders through `<Field>` and the field
// registry and validates with the same rules and message keys. The resource renderer dispatches
// its own action with the values; `check` and `refuse` show the problems.

import { useForm, useSelector } from "@tanstack/react-form";
import { useEffect, useRef, useState } from "react";
import type { AdminData } from "../data/client";
import type { FieldDescription, GroupDescription, SchemaDescription } from "../data/schema";
import { createLeafForm, type LeafForm } from "./model";
import type { LeafFormValues } from "./types";

/** The handle of a resource form's content type. */
export const RESOURCE_FORM_TYPE = "__resource";

export interface ResourceFormOptions {
  schema: SchemaDescription | null;
  /** The fields that render through the field registry. */
  fields: readonly FieldDescription[];
  /** The groups of struct and list fields. */
  groups: readonly GroupDescription[];
  /** The values, by input key; a widget's value included. */
  values: Readonly<Record<string, unknown>>;
  site: string;
  data?: AdminData | null;
}

/** A schema description with the resource form's content type and groups added. */
function withForm(options: ResourceFormOptions): SchemaDescription {
  const base: SchemaDescription = options.schema ?? {
    site_groups: [],
    capabilities: [],
    schema: {},
  };
  return {
    ...base,
    schema: {
      ...base.schema,
      content_types: [
        ...(base.schema.content_types ?? []),
        {
          handle: RESOURCE_FORM_TYPE,
          label: { en: "" },
          label_plural: { en: "" },
          children: [],
          routable: false,
          title: "",
          fields: options.fields,
        },
      ],
      groups: [...(base.schema.groups ?? []), ...options.groups],
    },
  };
}

/** A resource form. */
export function createResourceForm(options: ResourceFormOptions): LeafForm {
  return createLeafForm({
    schema: withForm(options),
    contentType: RESOURCE_FORM_TYPE,
    values: { slug: "", fields: { ...options.values } },
    baseVersion: null,
    site: options.site,
    data: options.data ?? null,
  });
}

/**
 * A resource form for a component: made on the first render, destroyed when the component unmounts.
 * It keeps the values of the first render; `loadDocument` gives it others.
 */
export function useResourceForm(options: ResourceFormOptions): LeafForm {
  const [first] = useState(() => ({ slug: "", fields: { ...options.values } }));
  const api = useForm<
    LeafFormValues,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
    unknown
  >({ defaultValues: first });
  const [form] = useState(() =>
    createLeafForm({
      schema: withForm(options),
      contentType: RESOURCE_FORM_TYPE,
      values: first,
      baseVersion: null,
      site: options.site,
      data: options.data ?? null,
      api,
    }),
  );
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      // A remount in the same commit (React's strict mode) keeps the form.
      queueMicrotask(() => {
        if (!alive.current) form.destroy();
      });
    };
  }, [form]);
  return form;
}

/** The values of a resource form's fields, by input key; renders again when one changes. */
export function useFieldValues(form: LeafForm): Readonly<Record<string, unknown>> {
  return useSelector(form.api.store, (state) => state.values.fields);
}

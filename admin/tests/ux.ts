// The generated fixtures of the UX seed, typed for the admin's tests: the schema snapshot, the ten
// document snapshots, the vectors and the symbolic names of the seed with their UUIDs.

import { contentTypeOf, type FieldDescription, type SchemaDescription } from "../src/data/schema";
import { blankFields } from "../src/form/blank";
import { createLeafForm, type LeafForm, type LeafFormOptions } from "../src/form/model";
import type { Fields, LeafFormValues } from "../src/form/types";
import fixtureIds from "../../tests/e2e/fixture-ids.json";
import documents from "./fixtures/ux-documents.gen.json";
import schemaSnapshot from "./fixtures/ux-schema.gen.json";
import vectorFile from "./fixtures/vectors.gen.json";

/** The UX schema snapshot. */
export const uxSchema = schemaSnapshot as unknown as SchemaDescription;

/**
 * The UX schema as the `ux-video` registration has it: an article has the embed field "Video", and
 * its body allows videos.
 */
export const videoSchema: SchemaDescription = (() => {
  const schema = structuredClone(uxSchema);
  const fields = contentTypeOf(schema, "article")?.fields as FieldDescription[];
  const at = fields.findIndex((field) => field.handle === "body");
  const body = fields[at] as FieldDescription & { options: { nodes: string[] } };
  body.options.nodes.push("embed");
  const label = { en: "Video", nl: "Video" };
  fields.splice(at, 0, {
    ...body,
    handle: "video",
    label,
    type: "embed",
    default: null,
    options: {},
  });
  return schema;
})();

/**
 * The UX schema with a table: the settings have the list "Opening hours", whose group has a field
 * of each type that fits a cell.
 */
export const tableSchema: SchemaDescription = (() => {
  const schema = structuredClone(uxSchema);
  const settings = contentTypeOf(schema, "settings")?.fields as FieldDescription[];
  const list = settings.find((field) => field.handle === "social_links") as FieldDescription;
  settings.push({
    ...list,
    handle: "opening_hours",
    label: { en: "Opening hours", nl: "Openingstijden" },
    options: { group: "opening-hours", min: null, max: 3, table: true },
  });
  const cell = (
    handle: string,
    type: string,
    label: string,
    options: Record<string, unknown>,
    rest: Partial<FieldDescription> = {},
  ): FieldDescription => ({
    ...list,
    handle,
    type,
    label: { en: label },
    help: null,
    default: null,
    options,
    ...rest,
  });
  const audience = [
    { value: "everyone", label: { en: "Everyone" } },
    { value: "members", label: { en: "Members" } },
  ];
  (schema.schema.groups as unknown[]).push({
    handle: "opening-hours",
    label: { en: "Opening hours" },
    fields: [
      cell("day", "text", "Day", { multiline: false, max: 5 }, { required: true, default: "" }),
      cell("places", "number", "Places", { integer: true, min: 1, max: 9, nullable: true }),
      cell("audience", "select", "Open to", { options: audience, nullable: true }),
      cell(
        "since",
        "date-time",
        "Since",
        { precision: "date-time" },
        { help: { en: "First day" } },
      ),
      cell("email", "email", "Email", {}),
      cell("closed", "boolean", "Closed", {}, { default: false }),
    ],
  });
  return schema;
})();

/** The symbolic names of the seed with their UUIDs: `ids["leaf.about"]`. */
export const ids: Readonly<Record<string, string>> = fixtureIds;

/** The UUID of a symbolic name; throws for an unknown name. */
export function id(name: string): string {
  const value = ids[name];
  if (value === undefined) throw new Error(`no fixture id ${name}`);
  return value;
}

/** A document snapshot: the output of `leaf_get`. */
export interface DocumentSnapshot {
  leaf: string;
  site: string;
  content_type: string;
  slug: string | null;
  title: string;
  status: string;
  version: number;
  fields: Fields;
  [key: string]: unknown;
}

export type DocumentName =
  | "leaf.about@demo-en"
  | "leaf.about@demo-nl"
  | "leaf.helloOxleaf@demo-en"
  | "leaf.helloOxleaf@demo-nl"
  | "leaf.home@demo-en"
  | "leaf.longPage@demo-en"
  | "leaf.mainMenu@demo-en"
  | "leaf.releaseNotes@demo-en"
  | "leaf.services@demo-en"
  | "leaf.settings@demo-en";

/** A fresh copy of a document snapshot, so a test may change it. */
export function uxDocument(name: DocumentName): DocumentSnapshot {
  const snapshot = (documents as unknown as Record<string, DocumentSnapshot>)[name];
  if (snapshot === undefined) throw new Error(`no document snapshot ${name}`);
  return structuredClone(snapshot);
}

/** The form values of a document snapshot. */
export function uxValues(name: DocumentName): LeafFormValues {
  const doc = uxDocument(name);
  return { slug: doc.slug ?? "", fields: doc.fields };
}

export interface ValidationVector {
  id: string;
  content_type: string;
  slug: string | null;
  fields: Fields;
  expected: { path: string; key: string; args: Record<string, string | number>; tier: string }[];
}

export interface RichTextVector {
  id: string;
  input: unknown;
  canonical: unknown;
}

/** `vectors.gen.json`. */
export const vectors = vectorFile as unknown as {
  validation: ValidationVector[];
  richtext: RichTextVector[];
  slugs: { input: string; expected: string }[];
};

/** The form texts as the app passes them: the toasts' translation keys. */
export function formTexts(
  t: (key: "toast.saved" | "toast.noChanges" | "toast.saveFailed" | "error.actionDenied") => string,
) {
  return {
    saved: () => t("toast.saved"),
    noChanges: () => t("toast.noChanges"),
    saveFailed: () => t("toast.saveFailed"),
    denied: () => t("error.actionDenied"),
  };
}

/** A toasts stub that records every toast requested. */
export function createToastStub() {
  const requested: {
    kind: "success" | "error" | "persistent";
    text: string;
    retry?: () => void;
  }[] = [];
  return {
    requested,
    success(text: string) {
      requested.push({ kind: "success", text });
    },
    error(text: string) {
      requested.push({ kind: "error", text });
    },
    persistent(text: string, retry?: () => void) {
      requested.push(
        retry === undefined ? { kind: "persistent", text } : { kind: "persistent", text, retry },
      );
    },
  };
}

/** "A leaf form on X": `createLeafForm` with the UX schema snapshot and the document snapshot X. */
export function leafForm(
  name: DocumentName,
  options: Partial<
    Omit<LeafFormOptions, "schema" | "contentType" | "values" | "site" | "leaf">
  > = {},
): LeafForm {
  const doc = uxDocument(name);
  return createLeafForm({
    schema: uxSchema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: doc.fields },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    ...options,
  });
}

/** "A create form for X under P on S". */
export function createForm(
  contentType: string,
  parent: string,
  site: string,
  options: Partial<
    Omit<LeafFormOptions, "schema" | "contentType" | "values" | "site" | "parent">
  > = {},
): LeafForm {
  return createLeafForm({
    schema: uxSchema,
    contentType,
    values: { slug: "", fields: blankFields(contentTypeOf(uxSchema, contentType)) },
    baseVersion: null,
    site,
    parent,
    followSlug: true,
    ...options,
  });
}

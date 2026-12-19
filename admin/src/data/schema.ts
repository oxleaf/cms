// The schema description: the output of `schema_describe`, read once after boot and kept for the
// lifetime of the document. Every panel, column, label and content type the admin shows comes
// from it.

import { createContext, useContext } from "react";
import type { ReadSchemaDescribeOutput } from "./contract.gen";

/** A label per admin language; English is always present. */
export type Labels = Readonly<{ en: string } & Partial<Record<string, string>>>;

export type SiteView = ReadSchemaDescribeOutput.SiteView;
export type SiteGroupView = ReadSchemaDescribeOutput.SiteGroupView;

/** One field of a content type, block or group. */
export interface FieldDescription {
  handle: string;
  type: string;
  label: Labels;
  help: Labels | null;
  required: boolean;
  shared: boolean;
  indexed: boolean;
  implicit: boolean;
  tab: string | null;
  width: string;
  default: unknown;
  options: Readonly<Record<string, unknown>>;
}

/** A tab of a content type's edit form. */
export interface TabDescription {
  handle: string;
  label: Labels;
}

/** One content type. */
export interface ContentTypeDescription {
  handle: string;
  label: Labels;
  label_plural: Labels;
  /** The content types a leaf of this type may have as children. */
  children: readonly string[];
  routable: boolean;
  title: string;
  fields: readonly FieldDescription[];
  /** The tabs of the form, in declared order; empty when the type has none. */
  tabs?: readonly TabDescription[];
  /** What the preview shows: the leaf's own page, the page at `path`, or nothing. */
  preview?: { target: "own" | "path" | "none"; path: string | null };
}

/** One block type. */
export interface BlockDescription {
  handle: string;
  label: Labels;
  label_plural: Labels;
  help: Labels | null;
  icon: string | null;
  fields: readonly FieldDescription[];
}

/** One field group: the fields of an embedded struct or of a list item. */
export interface GroupDescription {
  handle: string;
  label: Labels;
  fields: readonly FieldDescription[];
}

/** What every rich text field shares: the mark order and the allowed URL schemes. */
export interface RichTextCatalog {
  mark_order: readonly string[];
  url_schemes: readonly string[];
}

export type PanelKind = "list" | "tree" | "single";

/** One panel of a site group. */
export interface PanelDescription {
  handle: string;
  kind: PanelKind;
  label: Labels;
  columns: readonly string[];
  content_type: string | null;
  exclude: readonly string[];
  from: string | null;
  leaf: string | null;
  sort: string | null;
}

/** A heading of the sidebar with its panels. */
export interface PanelSection {
  heading: Labels;
  panels: readonly PanelDescription[];
}

interface SchemaBody {
  content_types?: readonly ContentTypeDescription[];
  blocks?: readonly BlockDescription[];
  groups?: readonly GroupDescription[];
  rich_text?: RichTextCatalog;
  panels?: readonly { site_group: string; sections: readonly PanelSection[] }[];
}

/** The asset settings of `schema_describe`: the upload limits, file types and transforms. */
export type AssetSettings = ReadSchemaDescribeOutput.AssetsConfigJson;

/** What `schema_describe` returns. */
export interface SchemaDescription {
  site_groups: readonly SiteGroupView[];
  capabilities: readonly string[];
  schema: SchemaBody;
  assets?: AssetSettings;
}

/** Narrows the output of `schema_describe` to what the admin reads. */
export function toSchema(output: ReadSchemaDescribeOutput.Root): SchemaDescription {
  return {
    site_groups: output.site_groups,
    capabilities: output.capabilities,
    schema: output.schema,
    assets: output.assets,
  };
}

export const SchemaContext = createContext<SchemaDescription | null>(null);

/** The schema description, or `null` without a session (or when it could not be read). */
export function useSchema(): SchemaDescription | null {
  return useContext(SchemaContext);
}

/** A site with its site group. */
export interface SitePlace {
  site: SiteView;
  group: SiteGroupView;
}

/** The site with this handle, with its group; `null` for a site the user holds nothing on. */
export function siteOf(schema: SchemaDescription, handle: string): SitePlace | null {
  for (const group of schema.site_groups) {
    const site = group.sites.find((candidate) => candidate.handle === handle);
    if (site !== undefined) return { site, group };
  }
  return null;
}

/** The content type with this handle. */
export function contentTypeOf(
  schema: SchemaDescription,
  handle: string | null | undefined,
): ContentTypeDescription | null {
  if (handle === null || handle === undefined) return null;
  return schema.schema.content_types?.find((type) => type.handle === handle) ?? null;
}

/**
 * Whether a leaf of `parent` may hold a leaf of the type `child`: the parent lists it, and a routable
 * child never goes under a non-routable parent. A routable parent may hold non-routable children,
 * its owned child leaves.
 */
export function allowsChild(
  schema: SchemaDescription,
  parent: ContentTypeDescription,
  child: string,
): boolean {
  if (!parent.children.includes(child)) return false;
  const type = contentTypeOf(schema, child);
  return type !== null && (parent.routable || !type.routable);
}

/** A string option of a field (`group` of a struct or list); the empty string when absent. */
export function stringOption(field: FieldDescription, name: string): string {
  const value = field.options[name];
  return typeof value === "string" ? value : "";
}

/** The block type with this handle. */
export function blockOf(schema: SchemaDescription, handle: string): BlockDescription | null {
  return schema.schema.blocks?.find((block) => block.handle === handle) ?? null;
}

/** The field group with this handle. */
export function groupOf(schema: SchemaDescription, handle: string): GroupDescription | null {
  return schema.schema.groups?.find((group) => group.handle === handle) ?? null;
}

/** The sections of a site group's panels, in declared order. */
export function panelSections(schema: SchemaDescription, group: string): readonly PanelSection[] {
  return schema.schema.panels?.find((entry) => entry.site_group === group)?.sections ?? [];
}

/** The panel with this handle in a site group. */
export function panelOf(
  schema: SchemaDescription,
  group: string,
  handle: string,
): PanelDescription | null {
  for (const section of panelSections(schema, group)) {
    const panel = section.panels.find((candidate) => candidate.handle === handle);
    if (panel !== undefined) return panel;
  }
  return null;
}

/** The field of a content type. */
export function fieldOf(
  type: ContentTypeDescription | null,
  handle: string,
): FieldDescription | null {
  return type?.fields.find((field) => field.handle === handle) ?? null;
}

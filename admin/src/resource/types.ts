// The JSON form of the resource descriptions that `resource_describe` returns. Every member is
// present; an absent option is `null` or empty. Node kinds this bundle does not know are typed as
// plain strings, so the renderer can show them as unsupported instead of failing.

/** A value reference: where a value comes from. */
export type RefJson =
  | { row: string }
  | { record: string }
  | { input: string }
  | { output: string }
  | { data: string }
  | { param: string }
  | { ctx: "user" | "site" }
  | { slot: "leaf" | "site" }
  | { value: unknown };

/** A condition over value references. */
export type CondJson =
  | { eq: [RefJson, unknown] }
  | { ne: [RefJson, unknown] }
  | { in: [RefJson, unknown[]] }
  | { null: RefJson }
  | { not_null: RefJson }
  | { current_user: RefJson }
  | { not: CondJson }
  | { all: CondJson[] };

/** An argument of a text: a value reference, or the resource's singular label or label. */
export type TextArgJson = RefJson | { singular: true } | { label: true };

/** A displayed string: a catalogue key, or an extension's text already in the user's language. */
export type TextJson =
  | { key: string; args?: Readonly<Record<string, TextArgJson>> }
  | { text: string; args?: Readonly<Record<string, TextArgJson>> };

export interface ToneJson {
  tone: string;
  text: TextJson;
}

export interface ColumnJson {
  kind: string;
  member: string | null;
  template: string | null;
  header: TextJson;
  sort: string | null;
  link: "detail" | null;
  null_text: TextJson | null;
  fallback: string | null;
  /** Muted text after the value: a template over the row (an extension's) or a text (a core one's). */
  secondary: { template: string | null; text: TextJson | null; when: CondJson } | null;
  tones: Readonly<Record<string, ToneJson>>;
  badges: readonly { when: CondJson; tone: string; text: TextJson }[];
  source: string | null;
  site_member: string | null;
  widget: string | null;
  /** The value is a person's name, shown after the initials in an avatar (a core column). */
  avatar: boolean;
  /** The colour of the dot before a value's label: `positive`, `pending`, `neutral` (core). */
  dots: Readonly<Record<string, string>>;
}

/** Where the options of a filter or a select field come from. */
export type OptionsJson =
  | { fixed: readonly [string, TextJson][] }
  | { enum: string; values: readonly unknown[] }
  | { sites: true }
  | { site_groups: true }
  | { audit_codes: readonly string[] }
  | {
      read: {
        name: string;
        input: Readonly<Record<string, RefJson>>;
        value: string;
        label: string;
      };
    };

export interface FilterJson {
  kind: string;
  /** The query parameter. */
  key: string;
  /** The read's input the value goes to. */
  input: string;
  /** The type the value takes in that input: `boolean`, `integer` or `string`. */
  type: string;
  label: TextJson;
  options: OptionsJson | null;
}

export interface SuccessJson {
  toast: TextJson | null;
  then: "reload" | "remove_row" | "to_index" | "to_detail";
}

export interface FormFieldJson {
  type: string;
  widget: string | null;
  input: string;
  label: TextJson;
  required: boolean;
  help: TextJson | null;
  default: unknown;
  prefill: string;
  options: OptionsJson | null;
  limits: {
    max_length: number | null;
    min: number | null;
    max: number | null;
    integer: boolean;
    min_count: number | null;
    max_count: number | null;
  } | null;
  relation: readonly string[] | null;
  link_types: readonly string[] | null;
  url_accepts_path: boolean;
  items: readonly FormFieldJson[];
}

export interface FormJson {
  kind: "form";
  mode: "create" | "update";
  layout: "page" | "dialog" | "inline";
  title: TextJson | null;
  action: string;
  version: string | null;
  fields: readonly FormFieldJson[];
  submit: TextJson;
  success: SuccessJson;
  /** The error texts by kind or `kind:reason`, as a control's. */
  errors: Readonly<Record<string, TextJson>>;
}

export interface ControlJson {
  kind: string;
  action: string | null;
  by: { member: string; actions: Readonly<Record<string, string>> } | null;
  label: TextJson;
  needs: readonly string[];
  user_only: boolean;
  input: Readonly<Record<string, RefJson>>;
  form: FormJson | null;
  confirm: { danger: boolean; title: TextJson; text: TextJson | null; confirm: TextJson } | null;
  result: {
    text: TextJson | null;
    member: string;
    label: TextJson;
    copy: TextJson;
    copied: TextJson | null;
    done: TextJson;
  } | null;
  success: SuccessJson;
  errors: Readonly<Record<string, TextJson>>;
  visible_when: CondJson | null;
  disabled_when: { when: CondJson; reason: TextJson } | null;
  to:
    | { resource: string; query: Readonly<Record<string, RefJson>> }
    | { leaf: RefJson; site: RefJson }
    | null;
  widget: string | null;
}

export interface TableJson {
  read: string;
  input: Readonly<Record<string, RefJson>>;
  search: { label: TextJson } | null;
  columns: readonly ColumnJson[];
  filters: readonly FilterJson[];
  sort: { keys: readonly string[]; default: string } | null;
  row_controls: readonly ControlJson[];
  header_controls: readonly ControlJson[];
  intro: TextJson | null;
  empty: TextJson | null;
  filtered_empty: TextJson | null;
  caption: TextJson;
}

export type SectionJson =
  | { kind: "fields"; heading: TextJson | null; columns: readonly ColumnJson[] }
  | {
      kind: "checklist";
      heading: TextJson;
      member: string;
      rows: readonly [string, TextJson][];
      yes: TextJson;
      no: TextJson;
    }
  | { kind: "list"; heading: TextJson; member: string; source: string }
  | { kind: "table"; heading: TextJson; member: string; columns: readonly ColumnJson[] }
  | { kind: "related"; name: string; heading: TextJson | null; table: TableJson }
  | { kind: "form"; form: FormJson }
  | { kind: string };

export interface DetailJson {
  read: string;
  key_input: string;
  header_controls: readonly ControlJson[];
  badges: readonly { member: string; tones: Readonly<Record<string, ToneJson>> }[];
  tabs: readonly { handle: string; label: TextJson; sections: readonly SectionJson[] }[];
  sections: readonly SectionJson[];
}

export interface ResourceJson {
  handle: string;
  namespace: string | null;
  scope: "install" | "site";
  label: TextJson;
  singular: TextJson;
  paths: { index: string; create: string | null; detail: string | null };
  screens: { index: string; create: string | null; detail: string | null };
  needs: readonly string[];
  nav: boolean;
  record_key: string;
  title: string | null;
  audit_target: string | null;
  fault: string | null;
  index: TableJson;
  create: FormJson | null;
  detail: DetailJson | null;
}

/** A leaf slot: a tab or a card on the edit screen of the leaves of its content types. */
export interface SlotJson {
  handle: string;
  kind: "tab" | "card";
  label: TextJson;
  content_types: readonly string[];
  resource: string;
  leaf_input: string;
  site_input: string | null;
  /** A card's rows; `null` for a tab. */
  limit: number | null;
}

/** What `resource_describe` returns. */
export interface ResourceDescription {
  resources: readonly ResourceJson[];
  extensions: readonly { namespace: string; label: TextJson }[];
  nav: readonly {
    namespace: string;
    heading: TextJson;
    items: readonly { resource: string; label: TextJson; path: string }[];
  }[];
  slots: readonly SlotJson[];
  labels: {
    capabilities: Readonly<Record<string, TextJson>>;
    audit_codes: Readonly<Record<string, TextJson>>;
    target_kinds: Readonly<Record<string, TextJson>>;
    messages: Readonly<Record<string, TextJson>>;
  };
}

/** A page of an index read; a list read has `items` only. */
export interface Rows {
  items: readonly Record<string, unknown>[];
  total?: number;
  page?: number;
  per_page?: number;
}

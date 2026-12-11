// The client's validation of a leaf form: the server's rules for the input of a write, both tiers,
// in the browser, with the same message keys, arguments and tiers. The server validates every write
// again and is authoritative; rules that need server state are left to it (slugs, allowed children,
// the type of a reference's target, permissions), and so are unknown keys, which the save leaves out
// (`known.ts`).

import {
  blockOf,
  contentTypeOf,
  groupOf,
  type FieldDescription,
  type SchemaDescription,
} from "../../data/schema";
import { childPath } from "../paths";
import type { RefStore } from "../refs";
import type { FieldPath, LeafFormValues, Problem, Tier } from "../types";
import {
  linkTargetProblem,
  richTextIsEmpty,
  richTextReferences,
  richTextViolation,
  type RichTextProfile,
} from "./richtext";
import {
  codePoints,
  decimal,
  hasControlCharacter,
  identifier,
  integer,
  isBlank,
  parseDate,
  parseDateTime,
  trimBlank,
  validEmail,
} from "./rules";

const MAX_NESTING = 8;
const MAX_DOCUMENT_BYTES = 1_048_576;
const MAX_LINK_TEXT_CHARS = 200;
const LINK_TYPES = ["page", "url", "email", "phone"] as const;

type Args = Problem["args"];
type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

type Options = Readonly<Record<string, unknown>>;

function num(options: Options, name: string): number | null {
  const value = options[name];
  return typeof value === "number" ? value : null;
}

function flag(options: Options, name: string): boolean {
  return options[name] === true;
}

function textOption(options: Options, name: string): string {
  const value = options[name];
  return typeof value === "string" ? value : "";
}

function stringList(options: Options, name: string): readonly string[] | null {
  const value = options[name];
  return Array.isArray(value)
    ? value.filter((entry): entry is string => typeof entry === "string")
    : null;
}

function numbers(options: Options, name: string): readonly number[] {
  const value = options[name];
  return Array.isArray(value)
    ? value.filter((entry): entry is number => typeof entry === "number")
    : [];
}

/** The values of a select's or multi-select's options. */
function optionValues(options: Options): string[] {
  const value = options["options"];
  if (!Array.isArray(value)) return [];
  return value
    .map((entry: unknown) =>
      typeof entry === "object" && entry !== null
        ? (entry as { value?: unknown }).value
        : undefined,
    )
    .filter((entry): entry is string => typeof entry === "string");
}

function count(value: unknown): number {
  return Array.isArray(value) ? value.length : 0;
}

/** One walk over a document: the problems in document order and the identifiers met so far. */
class Walk {
  readonly problems: Problem[] = [];
  readonly #uids = new Set<string>();
  #depth = 0;

  constructor(
    readonly schema: SchemaDescription,
    readonly refs: RefStore,
  ) {}

  report(path: FieldPath, key: string, tier: Tier = "save", args: Args = {}): void {
    this.problems.push({ path, key, args, tier, origin: "client" });
  }

  get schemes(): readonly string[] {
    return this.schema.schema.rich_text?.url_schemes ?? ["http", "https"];
  }

  /** The fields of an object: a document, an embedded struct, a block or a list item. */
  fields(fields: readonly FieldDescription[], object: Json, path: FieldPath): void {
    for (const field of fields) {
      const value = field.handle in object ? object[field.handle] : field.default;
      this.field(field, value, childPath(path, { field: field.handle }));
    }
  }

  field(field: FieldDescription, input: unknown, path: FieldPath): void {
    const options = field.options;
    let value: unknown;
    switch (field.type) {
      case "text":
        value = this.text(options, input, path);
        break;
      case "number":
        value = this.number(options, input, path);
        break;
      case "boolean":
        if (typeof input !== "boolean") this.report(path, "validation.type");
        return;
      case "date-time":
        value = this.dateTime(options, input, path);
        break;
      case "email":
        value = this.email(input, path);
        break;
      case "select":
        value = this.select(options, input, path);
        break;
      case "multi-select":
        value = this.multiSelect(options, input, path);
        break;
      case "relation":
        value = this.identifiers(options, input, path, "validation.maxChoices", "leaf");
        break;
      case "asset":
        value = this.identifiers(options, input, path, "blocks.max", "asset");
        break;
      case "link":
        value = this.link(options, input, path);
        break;
      case "rich-text":
        value = this.richText(options, input, path);
        break;
      case "struct":
        this.struct(options, input, path);
        return;
      case "blocks":
      case "list":
        this.collection(field, input, path);
        return;
      default:
        // A field type this admin does not know: the server checks it.
        return;
    }
    if (value !== undefined) this.publishRules(field, value, path);
  }

  stringRule(text: string, path: FieldPath): void {
    if (hasControlCharacter(text)) this.report(path, "validation.controlCharacter");
  }

  text(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): unknown {
    if (input === null) return "";
    if (typeof input !== "string") {
      this.report(path, "validation.type");
      return undefined;
    }
    const multiline = flag(options, "multiline");
    const stored = multiline ? input.replace(/\r\n?/g, "\n") : input;
    if (!multiline && /[\n\r]/.test(input)) this.report(path, "validation.singleLine");
    const max = num(options, "max");
    if (max !== null && codePoints(stored) > max) {
      this.report(path, "validation.maxLength", "save", { max });
    }
    this.stringRule(stored, path);
    return stored;
  }

  number(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): unknown {
    const nullable = flag(options, "nullable");
    if (nullable && input === null) return null;
    const isInteger = flag(options, "integer");
    const min = num(options, "min");
    const max = num(options, "max");
    const value = isInteger ? integer(input) : decimal(input);
    const within =
      value !== null && (min === null || value >= min) && (max === null || value <= max);
    if (within) return value;
    const [range, atLeast, atMost, plain] = isInteger
      ? ["validation.intRange", "validation.intMin", "validation.intMax", "validation.int"]
      : [
          "validation.numberRange",
          "validation.numberMin",
          "validation.numberMax",
          "validation.number",
        ];
    const key =
      min !== null && max !== null ? range : min !== null ? atLeast : max !== null ? atMost : plain;
    const args: Args = {};
    if (min !== null) args["min"] = min;
    if (max !== null) args["max"] = max;
    this.report(path, key, "save", args);
    return undefined;
  }

  dateTime(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): unknown {
    const date = textOption(options, "precision") === "date";
    const key = date ? "validation.date" : "validation.dateTime";
    if (input === null) return null;
    if (typeof input !== "string") {
      this.report(path, key);
      return undefined;
    }
    const stored = date ? parseDate(input) : parseDateTime(input);
    if (stored === null) this.report(path, key);
    this.stringRule(input, path);
    return stored ?? undefined;
  }

  email(input: unknown, path: FieldPath): unknown {
    if (input === null) return null;
    if (typeof input !== "string") {
      this.report(path, "validation.type");
      return undefined;
    }
    let stored: unknown;
    if (trimBlank(input) === "") stored = null;
    else if (validEmail(input)) stored = trimBlank(input);
    else this.report(path, "validation.email");
    this.stringRule(input, path);
    return stored;
  }

  select(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): unknown {
    if (flag(options, "nullable") && input === null) return null;
    const values = optionValues(options);
    const valid = typeof input === "string" && values.includes(input);
    if (!valid) this.report(path, "validation.option");
    if (typeof input === "string") this.stringRule(input, path);
    return valid ? input : undefined;
  }

  multiSelect(
    options: Readonly<Record<string, unknown>>,
    input: unknown,
    path: FieldPath,
  ): unknown {
    if (input === null) return [];
    if (!Array.isArray(input)) {
      this.report(path, "validation.type");
      return undefined;
    }
    const values = optionValues(options);
    const elements = input as readonly unknown[];
    const chosen = values.filter((value) => elements.includes(value));
    if (elements.some((element) => typeof element !== "string" || !values.includes(element))) {
      this.report(path, "validation.option");
    }
    const max = num(options, "max");
    if (max !== null && chosen.length > max) {
      this.report(path, "validation.maxChoices", "save", { max });
    }
    if (elements.some((element) => typeof element === "string" && hasControlCharacter(element))) {
      this.report(path, "validation.controlCharacter");
    }
    return chosen;
  }

  /** Relation and asset fields. */
  identifiers(
    options: Readonly<Record<string, unknown>>,
    input: unknown,
    path: FieldPath,
    maxKey: string,
    kind: "leaf" | "asset",
  ): unknown {
    const multiple = flag(options, "multiple");
    let elements: readonly unknown[];
    if (!multiple && input === null) return null;
    if (multiple && input === null) return [];
    if (!multiple && typeof input === "string") elements = [input];
    else if (multiple && Array.isArray(input)) elements = input as readonly unknown[];
    else {
      this.report(path, "validation.type");
      return undefined;
    }
    const ids = elements.map(identifier).filter((id): id is string => id !== null);
    const malformed = ids.length < elements.length;
    if (malformed) this.report(path, "validation.type");
    if (new Set(ids).size < ids.length) this.report(path, "validation.duplicate");
    const max = num(options, "max");
    if (max !== null && ids.length > max) this.report(path, maxKey, "save", { max });
    if (elements.some((element) => typeof element === "string" && hasControlCharacter(element))) {
      this.report(path, "validation.controlCharacter");
    }
    if (malformed) return undefined;
    this.missing(kind, ids, path);
    return multiple ? ids : (ids[0] ?? null);
  }

  /** A reference whose summary in the store is `null` is a missing item. */
  missing(kind: "leaf" | "asset", ids: readonly string[], path: FieldPath): void {
    const store = kind === "leaf" ? this.refs.leaves : this.refs.assets;
    if (ids.some((id) => store.has(id) && store.get(id) === null)) {
      this.pendingMissing.push(path);
    }
  }

  /** Missing items found while a value was checked, reported after its own publish rules. */
  pendingMissing: FieldPath[] = [];

  link(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): unknown {
    if (input === null) return null;
    const linkTypes = stringList(options, "link_types") ?? LINK_TYPES;
    const parsed = isObject(input) ? parseLink(input) : "malformed";
    if (parsed === "malformed") {
      this.report(path, "validation.type");
      return undefined;
    }
    if (!linkTypes.includes(parsed.type)) this.report(path, "validation.linkType");
    if (parsed.target === null) return null;
    // A link field of a resource form may let its URL input take a path (`url_accepts_path`).
    const pathUrl =
      options["url_accepts_path"] === true &&
      parsed.type === "url" &&
      /^\/(?![/\\])\S*$/.test(parsed.target);
    const key = pathUrl
      ? null
      : linkTargetProblem({ type: parsed.type, [parsed.type]: parsed.target }, this.schemes);
    if (key !== null) {
      this.report(
        path,
        options["url_accepts_path"] === true && key === "validation.url"
          ? "redirect.targetInvalid"
          : key,
      );
    }
    if (parsed.text !== null && codePoints(parsed.text) > MAX_LINK_TEXT_CHARS) {
      this.report(path, "validation.maxLength", "save", { max: MAX_LINK_TEXT_CHARS });
    }
    const carried = [parsed.type === "page" ? null : parsed.target, parsed.text];
    if (carried.some((entry) => entry !== null && hasControlCharacter(entry))) {
      this.report(path, "validation.controlCharacter");
    }
    if (parsed.type === "page") this.missing("leaf", [parsed.target], path);
    return input;
  }

  richText(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): unknown {
    if (input === null) return { type: "doc", content: [{ type: "paragraph" }] };
    if (!isObject(input)) {
      this.report(path, "validation.type");
      return undefined;
    }
    const profile: RichTextProfile = {
      nodes: stringList(options, "nodes") ?? [],
      marks: stringList(options, "marks") ?? [],
      heading_levels: numbers(options, "heading_levels"),
      link_types: stringList(options, "link_types") ?? [],
    };
    const violation = richTextViolation(input, profile, this.schemes);
    if (violation?.kind === "structure") {
      this.report(path, "validation.richText", "save", {
        reason: violation.reason,
        at: violation.at,
      });
      return undefined;
    }
    if (violation?.kind === "rule") this.report(path, violation.key);
    const references = richTextReferences(input);
    this.missing("leaf", references.leaves, path);
    this.missing("asset", references.assets, path);
    return input;
  }

  struct(options: Readonly<Record<string, unknown>>, input: unknown, path: FieldPath): void {
    const group = groupOf(this.schema, textOption(options, "group"));
    const fields = group?.fields ?? [];
    if (input === null) {
      this.fields(fields, {}, path);
      return;
    }
    if (!isObject(input)) {
      this.report(path, "validation.type");
      return;
    }
    this.fields(fields, input, path);
  }

  collection(field: FieldDescription, input: unknown, path: FieldPath): void {
    const blocks = field.type === "blocks";
    const options = field.options;
    if (input !== null && !Array.isArray(input)) {
      this.report(path, "validation.type");
      return;
    }
    const elements = (input ?? []) as readonly unknown[];
    const objects = elements.filter(isObject);
    const level = this.#depth + 1;
    const tooDeep = level > MAX_NESTING && elements.length > 0;
    if (objects.length < elements.length) this.report(path, "validation.type");
    if (
      objects.some((object) => object["_uid"] !== undefined && identifier(object["_uid"]) === null)
    ) {
      this.report(path, "validation.uid");
    }
    const max = num(options, "max");
    if (max !== null && objects.length > max) {
      this.report(path, "blocks.max", "save", { max });
    }
    if (tooDeep) this.report(path, "validation.nesting", "save", { max: MAX_NESTING });
    const min = num(options, "min");
    if (field.required && objects.length === 0) this.report(path, "validation.required", "publish");
    else if (min !== null && objects.length < min) {
      if (blocks) {
        const allowed = stringList(options, "blocks") ?? [];
        const block = allowed.length === 1 ? (allowed[0] ?? null) : null;
        this.report(path, "blocks.min", "publish", { min, block });
      } else {
        this.report(path, "validation.minItems", "publish", { min });
      }
    }
    if (tooDeep) return;
    this.#depth = level;
    for (const object of objects) {
      const raw = object["_uid"];
      if (raw !== undefined && identifier(raw) === null) continue;
      const uid = typeof raw === "string" ? raw : null;
      const itemPath = uid === null ? path : childPath(path, { uid });
      if (uid !== null) {
        if (this.#uids.has(uid.toLowerCase())) this.report(itemPath, "validation.uid");
        this.#uids.add(uid.toLowerCase());
      }
      if (blocks) {
        const allowed = stringList(options, "blocks") ?? [];
        const type = object["_type"];
        if (typeof type !== "string" || !allowed.includes(type)) {
          this.report(itemPath, "blocks.notAllowed", "save", {
            block: typeof type === "string" ? type : null,
          });
          continue;
        }
        this.fields(blockOf(this.schema, type)?.fields ?? [], object, itemPath);
      } else {
        const group = groupOf(this.schema, textOption(options, "group"));
        this.fields(group?.fields ?? [], object, itemPath);
      }
    }
    this.#depth = level - 1;
  }

  /**
   * The publish-tier rules of a field's own value, on its normalized value: `required` and empty,
   * and the minimum of a multi-select, a multiple relation and a multiple asset field. Then the
   * missing items the value refers to.
   */
  publishRules(field: FieldDescription, value: unknown, path: FieldPath): void {
    const missing = this.pendingMissing;
    this.pendingMissing = [];
    const options = field.options;
    const multiple = flag(options, "multiple");
    const min = num(options, "min");
    if (field.type === "multi-select" || (field.type === "relation" && multiple)) {
      this.minimum(field, count(value), min, "validation.minChoices", path);
    } else if (field.type === "asset" && multiple) {
      this.minimum(field, count(value), min, "validation.minItems", path);
    } else if (field.required && isEmpty(field.type, value)) {
      this.report(path, "validation.required", "publish");
    }
    for (const at of missing) this.report(at, "validation.missingItem", "publish");
  }

  minimum(
    field: FieldDescription,
    items: number,
    min: number | null,
    key: string,
    path: FieldPath,
  ): void {
    if (field.required && items === 0) this.report(path, "validation.required", "publish");
    else if (min !== null && items < min) this.report(path, key, "publish", { min });
  }
}

function isEmpty(type: string, value: unknown): boolean {
  if (type === "text") return typeof value === "string" && isBlank(value);
  if (type === "rich-text") return richTextIsEmpty(value);
  if (Array.isArray(value)) return value.length === 0;
  return value === null || value === undefined;
}

/** A link object read as input: its type, its trimmed target (`null` when incomplete) and text. */
function parseLink(
  object: Json,
): { type: (typeof LINK_TYPES)[number]; target: string | null; text: string | null } | "malformed" {
  const type = object["type"];
  if (typeof type !== "string" || !(LINK_TYPES as readonly string[]).includes(type))
    return "malformed";
  const linkType = type as (typeof LINK_TYPES)[number];
  const rawText = object["text"];
  let text: string | null = null;
  if (typeof rawText === "string") text = rawText === "" ? null : rawText;
  else if (rawText !== null && rawText !== undefined) return "malformed";
  if (
    linkType === "url" &&
    object["new_tab"] !== undefined &&
    typeof object["new_tab"] !== "boolean"
  ) {
    return "malformed";
  }
  const member = linkType === "page" ? "leaf" : linkType;
  const raw = object[member];
  if (raw === undefined || raw === null || raw === "")
    return { type: linkType, target: null, text };
  if (linkType === "page") {
    const leaf = identifier(raw);
    return leaf === null ? "malformed" : { type: linkType, target: leaf, text };
  }
  if (typeof raw !== "string") return "malformed";
  const trimmed = trimBlank(raw);
  return { type: linkType, target: trimmed === "" ? null : trimmed, text };
}

/** Whether the compact JSON form of the document is longer than the limit in UTF-8 bytes. */
function tooLarge(fields: unknown): boolean {
  const text = JSON.stringify(fields);
  // A UTF-16 unit is at most 3 UTF-8 bytes, so a short text needs no encoding.
  return (
    text.length * 3 > MAX_DOCUMENT_BYTES &&
    new TextEncoder().encode(text).length > MAX_DOCUMENT_BYTES
  );
}

/**
 * Every problem of the form's values, in document order: the rules of a write that depend only on
 * the document and the schema description, plus the missing items the reference store knows of.
 */
export function validate(
  schema: SchemaDescription,
  contentType: string,
  values: LeafFormValues,
  refs: RefStore,
): Problem[] {
  const type = contentTypeOf(schema, contentType);
  if (type === null) return [];
  const walk = new Walk(schema, refs);
  walk.fields(type.fields, values.fields, []);
  if (tooLarge(values.fields)) {
    walk.report([], "validation.documentTooLarge", "save", { max_bytes: MAX_DOCUMENT_BYTES });
  }
  return walk.problems;
}

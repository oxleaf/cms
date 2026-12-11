// Value references and conditions: where a value of a description comes from, resolved when the
// renderer needs it. A reference to a missing member resolves to `null`.

import type { CondJson, RefJson } from "./types";

/** What references resolve against. */
export interface RefScope {
  row?: unknown;
  record?: unknown;
  input?: unknown;
  output?: unknown;
  data?: unknown;
  params?: Readonly<Record<string, string>>;
  /** The signed-in user's identifier. */
  user?: string | null;
  /** The current site's handle. */
  site?: string | null;
  /**
   * In a leaf slot: the leaf and the site of the edit screen, the inputs a form sends for them
   * without rendering their fields, and the reload of the slot's own table.
   */
  slot?: {
    leaf: string;
    site: string;
    fixed?: Readonly<Record<string, unknown>>;
    reload?: () => Promise<void>;
  } | null;
}

/** The member of `value` at a dot-separated path; `null` when one is missing. */
export function memberAt(value: unknown, path: string): unknown {
  let current: unknown = value;
  for (const key of path.split(".")) {
    if (typeof current !== "object" || current === null || Array.isArray(current)) return null;
    const next = (current as Record<string, unknown>)[key];
    if (next === undefined) return null;
    current = next;
  }
  return current ?? null;
}

/** A value as text: a string as it is, a number or boolean written out, anything else as JSON. */
export function str(value: unknown): string {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value === null || value === undefined) return "";
  return JSON.stringify(value);
}

/** The value a reference names. */
export function resolveRef(ref: RefJson, scope: RefScope): unknown {
  if ("row" in ref) return memberAt(scope.row, ref.row);
  if ("record" in ref) return memberAt(scope.record, ref.record);
  if ("input" in ref) return memberAt(scope.input, ref.input);
  if ("output" in ref) return memberAt(scope.output, ref.output);
  if ("data" in ref) return memberAt(scope.data, ref.data);
  if ("param" in ref) return scope.params?.[ref.param] ?? null;
  if ("ctx" in ref) return (ref.ctx === "user" ? scope.user : scope.site) ?? null;
  if ("slot" in ref)
    return scope.slot === undefined || scope.slot === null ? null : scope.slot[ref.slot];
  return ref.value;
}

function same(a: unknown, b: unknown): boolean {
  return a === b || (typeof a === typeof b && JSON.stringify(a) === JSON.stringify(b));
}

/** Whether a condition holds. */
export function holds(cond: CondJson, scope: RefScope): boolean {
  if ("eq" in cond) return same(resolveRef(cond.eq[0], scope), cond.eq[1]);
  if ("ne" in cond) return !same(resolveRef(cond.ne[0], scope), cond.ne[1]);
  if ("in" in cond) {
    const value = resolveRef(cond.in[0], scope);
    return cond.in[1].some((candidate) => same(value, candidate));
  }
  if ("null" in cond) return resolveRef(cond.null, scope) === null;
  if ("not_null" in cond) return resolveRef(cond.not_null, scope) !== null;
  if ("current_user" in cond) {
    const value = resolveRef(cond.current_user, scope);
    return (
      value !== null && scope.user !== undefined && scope.user !== null && value === scope.user
    );
  }
  if ("not" in cond) return !holds(cond.not, scope);
  return cond.all.every((inner) => holds(inner, scope));
}

/** The input a control sends: its references resolved, `null` members left out. */
export function resolveInput(
  input: Readonly<Record<string, RefJson>>,
  scope: RefScope,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [key, ref] of Object.entries(input)) {
    const value = resolveRef(ref, scope);
    if (value !== null) out[key] = value;
  }
  return out;
}

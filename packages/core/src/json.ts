export type JsonObject = Record<string, unknown>;

export function isObject(value: unknown): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** A member of a value read from JSON; never one inherited from `Object.prototype`. */
export function own(value: unknown, key: string): unknown {
  return isObject(value) && Object.hasOwn(value, key) ? value[key] : undefined;
}

/** Sets a member even when its name is `__proto__`. */
export function define(target: JsonObject, key: string, value: unknown): void {
  Object.defineProperty(target, key, {
    value,
    enumerable: true,
    writable: true,
    configurable: true,
  });
}

export function string(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

/** A text with at least one character. */
export function nonEmpty(value: unknown): string | undefined {
  const text = string(value);
  return text === "" ? undefined : text;
}

export function deepEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (Array.isArray(a)) {
    return Array.isArray(b) && a.length === b.length && a.every((item, i) => deepEqual(item, b[i]));
  }
  if (!isObject(a) || !isObject(b)) return false;
  const keys = Object.keys(a);
  return (
    keys.length === Object.keys(b).length &&
    keys.every((key) => Object.hasOwn(b, key) && deepEqual(a[key], b[key]))
  );
}

const HEX = /^[0-9a-f]{32}$/;
const NIL = "0".repeat(32);

function hyphenated(hex: string): string {
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** The 32 hex digits of a hyphenated UUID, lower-cased, or undefined. */
function hexOfHyphenated(text: string): string | undefined {
  if (text.length !== 36) return undefined;
  for (const at of [8, 13, 18, 23]) if (text[at] !== "-") return undefined;
  const hex = text.replaceAll("-", "").toLowerCase();
  return HEX.test(hex) ? hex : undefined;
}

/**
 * The key of a leaf or asset identifier: the hyphenated form of a UUID in any letter case, not
 * the nil UUID, written in lower case.
 */
export function idKey(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const hex = hexOfHyphenated(value);
  return hex === undefined || hex === NIL ? undefined : hyphenated(hex);
}

/**
 * The `_uid` of a block or list item in its hyphenated lower-case form. It accepts what a UUID
 * parser accepts: the hyphenated, simple, braced and URN forms, the nil UUID included.
 */
export function uidText(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  let text = value;
  if (text.length === 45 && text.startsWith("urn:uuid:")) text = text.slice(9);
  else if (text.length === 38 && text.startsWith("{") && text.endsWith("}")) {
    text = text.slice(1, -1);
  }
  if (text.length === 32) {
    const hex = text.toLowerCase();
    return HEX.test(hex) ? hyphenated(hex) : undefined;
  }
  const hex = hexOfHyphenated(text);
  return hex === undefined ? undefined : hyphenated(hex);
}

// Deep structural equality of JSON-like values: what decides whether a form is dirty.

import { isRichTextDoc, normalizeDoc } from "../richtext/normalize";

/**
 * Whether `a` and `b` are equal as data: objects by their own keys regardless of key order, a key
 * whose value is `undefined` equal to an absent key, arrays in order, primitives by `Object.is`.
 * Two rich text documents are compared in their canonical form, so the editor's own form of a
 * document equals the stored one. Returns early on reference identity, so an untouched subtree
 * costs one comparison.
 */
export function equal(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (isRichTextDoc(a) && isRichTextDoc(b)) return plainEqual(normalizeDoc(a), normalizeDoc(b));
  return plainEqual(a, b);
}

function plainEqual(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  const aArray = Array.isArray(a);
  if (aArray !== Array.isArray(b)) return false;
  if (aArray) {
    const left = a as readonly unknown[];
    const right = b as readonly unknown[];
    if (left.length !== right.length) return false;
    for (let index = 0; index < left.length; index += 1) {
      if (!equal(left[index], right[index])) return false;
    }
    return true;
  }
  const left = a as Readonly<Record<string, unknown>>;
  const right = b as Readonly<Record<string, unknown>>;
  for (const key of Object.keys(left)) {
    if (!equal(left[key], right[key])) return false;
  }
  for (const key of Object.keys(right)) {
    if (left[key] === undefined && right[key] !== undefined) return false;
  }
  return true;
}

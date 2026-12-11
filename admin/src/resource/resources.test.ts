import { expect, test } from "vitest";
import english from "../i18n/locales/en.json";
import dutch from "../i18n/locales/nl.json";
import snapshot from "../../tests/fixtures/resources.gen.json";

/** Every text of a description: an object whose members are `key` or `text`, with `args`. */
function texts(value: unknown, out: Record<string, unknown>[] = []): Record<string, unknown>[] {
  if (Array.isArray(value)) {
    for (const item of value) texts(item, out);
  } else if (typeof value === "object" && value !== null) {
    const object = value as Record<string, unknown>;
    const keys = Object.keys(object).filter((key) => key !== "args");
    const isText =
      keys.length === 1 &&
      (typeof object["key"] === "string" || keys[0] === "text") &&
      (object["args"] === undefined || typeof object["args"] === "object");
    if (isText) out.push(object);
    for (const member of Object.values(object)) texts(member, out);
  }
  return out;
}

test("AC-ARES-22 every key of the core descriptions is in both bundles, and none is a text", () => {
  const found = texts(snapshot);
  const keys = found.flatMap((entry) => (typeof entry["key"] === "string" ? [entry["key"]] : []));
  expect(keys.length).toBeGreaterThan(50);
  const missing = keys.filter((key) => !(key in english) || !(key in dutch));
  expect(missing).toEqual([]);
  expect(found.filter((entry) => "text" in entry)).toEqual([]);
  expect(snapshot.resources.map((resource) => resource.handle)).toEqual([
    "users",
    "roles",
    "tokens",
    "audit",
    "redirects",
    "trash",
  ]);
});

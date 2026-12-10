// The bundle check: both bundles hold the same keys, no message is empty, every message parses in
// its locale with the same argument names in both languages, and no Dutch message puts an
// inflected "nieuw" before a label argument (grammatical gender is unknown for schema labels).

import { IntlMessageFormat } from "intl-messageformat";

export type Bundle = Readonly<Record<string, string>>;

type MessageFormatElement = ReturnType<IntlMessageFormat["getAst"]>[number];

/** The element types of the ICU message parser that carry an argument name. */
const TYPE = { argument: 1, number: 2, date: 3, time: 4, select: 5, plural: 6, tag: 8 } as const;

/** The argument names a parsed message uses, nested plural and select branches included. */
function argumentsOf(elements: readonly MessageFormatElement[], into: Set<string>): Set<string> {
  for (const element of elements) {
    const type: number = element.type;
    if (
      type === TYPE.argument ||
      type === TYPE.number ||
      type === TYPE.date ||
      type === TYPE.time
    ) {
      if ("value" in element && typeof element.value === "string") into.add(element.value);
    } else if (type === TYPE.plural || type === TYPE.select) {
      if ("value" in element && typeof element.value === "string") into.add(element.value);
      if ("options" in element) {
        for (const option of Object.values(element.options)) argumentsOf(option.value, into);
      }
    } else if (type === TYPE.tag && "children" in element) {
      argumentsOf(element.children, into);
    }
  }
  return into;
}

/** The argument names of a message, or the parse error. */
export function messageArguments(message: string, locale: string): string[] | Error {
  try {
    const format = new IntlMessageFormat(message, locale);
    return [...argumentsOf(format.getAst(), new Set())].sort();
  } catch (error) {
    return error instanceof Error ? error : new Error(String(error));
  }
}

/** Every problem of the two bundles, one line each; empty when they pass. */
export function checkBundles(english: Bundle, dutch: Bundle): string[] {
  const problems: string[] = [];
  const keys = new Set([...Object.keys(english), ...Object.keys(dutch)]);
  for (const key of [...keys].sort()) {
    const en = english[key];
    const nl = dutch[key];
    if (en === undefined) {
      problems.push(`${key}: only in nl.json`);
      continue;
    }
    if (nl === undefined) {
      problems.push(`${key}: only in en.json`);
      continue;
    }
    if (en.trim() === "") problems.push(`${key}: empty in en.json`);
    if (nl.trim() === "") problems.push(`${key}: empty in nl.json`);
    const enArgs = messageArguments(en, "en-GB");
    const nlArgs = messageArguments(nl, "nl-NL");
    if (enArgs instanceof Error) problems.push(`${key}: en.json does not parse: ${enArgs.message}`);
    if (nlArgs instanceof Error) problems.push(`${key}: nl.json does not parse: ${nlArgs.message}`);
    if (Array.isArray(enArgs) && Array.isArray(nlArgs) && enArgs.join(",") !== nlArgs.join(",")) {
      problems.push(
        `${key}: arguments differ: en {${enArgs.join(", ")}}, nl {${nlArgs.join(", ")}}`,
      );
    }
  }
  return problems;
}

/** An inflected "nieuw" or "nieuwe" right before a label argument. */
const GENDERED = /\bnieuwe?\s+\{[a-zA-Z]+\}/i;

/** The keys of the Dutch bundle whose message breaks the gender rule. */
export function genderProblems(dutch: Bundle): string[] {
  return Object.keys(dutch)
    .filter((key) => GENDERED.test(dutch[key] ?? ""))
    .sort();
}

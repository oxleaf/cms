// Compares the admin's bundles with the normative string catalogue: every key of the catalogue's
// table must exist in `en.json` and `nl.json` with exactly the table's English and Dutch text.
//
//   node admin/scripts/check-catalogue.mjs <catalogue.md> [--en <en.json>] [--nl <nl.json>]
//
// The catalogue is the Markdown table with the header `| Key | English | Dutch |` that follows the
// heading "String catalogue". A key cell may hold several keys separated by " / "; a key that
// starts with "." replaces the last segment of the row's first key; the two text cells are then
// split on " / " into as many parts. Exits 0 when the bundles match, 1 when a key is missing or
// differs (each such key is printed), 2 on a usage error.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));

/** The cells of a Markdown table row, without the outer pipes, trimmed. */
function cells(row) {
  const inner = row.trim().replace(/^\|/, "").replace(/\|$/, "");
  return inner.split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/\\\|/g, "|"));
}

/** The keys of a key cell, expanded. */
function keysOf(cell) {
  const parts = cell.split(" / ").map((part) => part.trim().replace(/^`/, "").replace(/`$/, ""));
  const first = parts[0] ?? "";
  const stem = first.includes(".") ? first.slice(0, first.lastIndexOf(".")) : first;
  return parts.map((part, index) => (index > 0 && part.startsWith(".") ? `${stem}${part}` : part));
}

/** Every `{ key, en, nl }` of the catalogue table. */
export function parseCatalogue(markdown) {
  const lines = markdown.split("\n");
  const heading = lines.findIndex((line) => /^#{1,6} .*String catalogue/.test(line));
  if (heading < 0) throw new Error("no heading with the text String catalogue");
  const header = lines.findIndex(
    (line, index) => index > heading && /^\|\s*Key\s*\|\s*English\s*\|\s*Dutch\s*\|\s*$/.test(line),
  );
  if (header < 0) throw new Error("no table | Key | English | Dutch | after the heading");
  const entries = [];
  for (let index = header + 2; index < lines.length && lines[index]?.startsWith("|"); index += 1) {
    const [keyCell = "", english = "", dutch = ""] = cells(lines[index] ?? "");
    const keys = keysOf(keyCell);
    const en = keys.length > 1 ? english.split(" / ") : [english];
    const nl = keys.length > 1 ? dutch.split(" / ") : [dutch];
    if (en.length !== keys.length || nl.length !== keys.length) {
      throw new Error(
        `row ${keyCell}: ${keys.length} keys but ${en.length} and ${nl.length} texts`,
      );
    }
    keys.forEach((key, position) => {
      entries.push({ key, en: (en[position] ?? "").trim(), nl: (nl[position] ?? "").trim() });
    });
  }
  return entries;
}

/** The keys whose text in a bundle differs from the catalogue, with the reason. */
export function compare(entries, english, dutch) {
  const problems = [];
  for (const entry of entries) {
    for (const [name, bundle, text] of [
      ["en", english, entry.en],
      ["nl", dutch, entry.nl],
    ]) {
      if (!Object.hasOwn(bundle, entry.key)) problems.push(`${entry.key}: missing in ${name}.json`);
      else if (bundle[entry.key] !== text)
        problems.push(
          `${entry.key}: ${name}.json has ${JSON.stringify(bundle[entry.key])}, the catalogue ${JSON.stringify(text)}`,
        );
    }
  }
  return problems;
}

function main(argv) {
  const args = [...argv];
  const catalogue = args.shift();
  let en = join(here, "../src/i18n/locales/en.json");
  let nl = join(here, "../src/i18n/locales/nl.json");
  while (args.length > 0) {
    const flag = args.shift();
    const value = args.shift();
    if (value === undefined) return usage();
    if (flag === "--en") en = value;
    else if (flag === "--nl") nl = value;
    else return usage();
  }
  if (catalogue === undefined) return usage();
  let entries;
  try {
    entries = parseCatalogue(readFileSync(catalogue, "utf8"));
  } catch (error) {
    console.error(`check-catalogue: ${error instanceof Error ? error.message : String(error)}`);
    return 2;
  }
  const problems = compare(
    entries,
    JSON.parse(readFileSync(en, "utf8")),
    JSON.parse(readFileSync(nl, "utf8")),
  );
  for (const problem of problems) console.error(problem);
  if (problems.length > 0) return 1;
  console.log(`check-catalogue: ${entries.length} keys match`);
  return 0;
}

function usage() {
  console.error("usage: check-catalogue.mjs <catalogue.md> [--en <en.json>] [--nl <nl.json>]");
  return 2;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}

// Checks the bundle budgets of the built admin: sums the gzip sizes of the JavaScript files of each
// measured graph and fails above a limit. The static graph of a view is the entry file plus every
// file reachable through `imports` (not `dynamicImports`) from the entry and from the view's chunk.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DIST = resolve(dirname(fileURLToPath(import.meta.url)), "../../crates/oxleaf/admin-dist");
const KB = 1024;
const manifest = JSON.parse(readFileSync(join(DIST, "manifest.json"), "utf8"));

/** The gzip size of a built file: its `.gz` sibling. */
function gzipSize(file) {
  const path = join(DIST, `${file}.gz`);
  return existsSync(path) ? statSync(path).size : statSync(join(DIST, file)).size;
}

/** The JavaScript files of the static graph of these manifest keys. */
function graph(keys) {
  const files = new Set();
  const seen = new Set();
  const visit = (key) => {
    if (seen.has(key) || manifest[key] === undefined) return;
    seen.add(key);
    const entry = manifest[key];
    if (entry.file.endsWith(".js")) files.add(entry.file);
    for (const next of entry.imports ?? []) visit(next);
  };
  for (const key of keys) visit(key);
  return files;
}

const sum = (files) => [...files].reduce((total, file) => total + gzipSize(file), 0);
const locale = "src/i18n/locales/en.json";
const view = (name) => sum(graph(["src/main.tsx", `src/routes/${name}.tsx`, locale]));

function walk(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

const richtextKey = Object.keys(manifest).find((key) => key.startsWith("src/richtext/"));
const b2Graph = new Set([
  ...graph(["src/main.tsx", "src/routes/panel.tree.tsx", locale]),
  ...graph(["src/main.tsx", "src/routes/panel.list.tsx", locale]),
]);
const measured = [
  ["B1", "static graph of auth.login with the active locale", view("auth.login"), 200 * KB],
  [
    "B2",
    "static graph of panel.tree and of panel.list with the active locale",
    Math.max(view("panel.tree"), view("panel.list")),
    400 * KB,
  ],
  [
    "B3",
    "the richtext chunk beyond B2",
    richtextKey === undefined
      ? 0
      : sum([...graph([richtextKey])].filter((file) => !b2Graph.has(file))),
    220 * KB,
  ],
  [
    "B4",
    "every JavaScript file",
    sum(
      walk(DIST)
        .filter((path) => path.endsWith(".js"))
        .map((path) => path.slice(DIST.length + 1)),
    ),
    1100 * KB,
  ],
  [
    "B5",
    "the whole admin-dist directory, uncompressed",
    walk(DIST).reduce((total, path) => total + statSync(path).size, 0),
    9 * KB * KB,
  ],
];

let over = false;
for (const [name, what, value, limit] of measured) {
  const ok = value <= limit;
  if (!ok) over = true;
  console.log(`${name} ${ok ? "ok" : "over"} ${String(value)} of ${String(limit)} bytes: ${what}`);
}
process.exit(over ? 1 : 0);

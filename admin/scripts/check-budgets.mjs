// Checks the bundle budgets of the built admin: sums the gzip sizes of the JavaScript files of each
// measured graph and fails above a limit. The static graph of a view is the entry file plus every
// file reachable through `imports` (not `dynamicImports`) from the entry and from the view's chunk.
// It fails as well when the manifest lacks a chunk a budget measures, which would count as nothing.
// The build output is `crates/oxleaf/admin-dist`, or the directory given as the first argument.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DIST =
  process.argv[2] === undefined
    ? resolve(dirname(fileURLToPath(import.meta.url)), "../../crates/oxleaf/admin-dist")
    : resolve(process.argv[2]);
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
    if (seen.has(key)) return;
    seen.add(key);
    const entry = manifest[key];
    if (entry === undefined) throw new Error(`manifest.json has no key ${key}`);
    if (entry.file.endsWith(".js")) files.add(entry.file);
    for (const next of entry.imports ?? []) visit(next);
  };
  for (const key of keys) visit(key);
  return files;
}

const sum = (files) => [...files].reduce((total, file) => total + gzipSize(file), 0);
const locale = "src/i18n/locales/en.json";
// The richtext chunk of section 2.9: the module the rich text field loads with a dynamic import.
const richtextKey = "src/richtext/RichTextEditor.tsx";
// The signed-in chrome (sidebar, header, their menus): the entry imports it dynamically, and every
// signed-in screen loads it before its first render, so B2 counts it.
const chromeKey = "src/app/Chrome.tsx";
const view = (name) => sum(graph(["src/main.tsx", `src/routes/${name}.tsx`, locale]));
const signedIn = (name) =>
  sum(graph(["src/main.tsx", chromeKey, `src/routes/${name}.tsx`, locale]));

const missing = [
  "src/main.tsx",
  locale,
  ...["auth.login", "panel.tree", "panel.list"].map((name) => `src/routes/${name}.tsx`),
  richtextKey,
  chromeKey,
].filter((key) => manifest[key] === undefined);
if (missing.length > 0) {
  console.log(`manifest.json lacks the measured chunks: ${missing.join(", ")}`);
  process.exit(1);
}

function walk(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

const b2Graph = new Set([
  ...graph(["src/main.tsx", chromeKey, "src/routes/panel.tree.tsx", locale]),
  ...graph(["src/main.tsx", chromeKey, "src/routes/panel.list.tsx", locale]),
]);
const measured = [
  ["B1", "static graph of auth.login with the active locale", view("auth.login"), 200 * KB],
  [
    "B2",
    "static graph of panel.tree and of panel.list with the signed-in chrome and the active locale",
    Math.max(signedIn("panel.tree"), signedIn("panel.list")),
    400 * KB,
  ],
  [
    "B3",
    "the richtext chunk beyond B2",
    sum([...graph([richtextKey])].filter((file) => !b2Graph.has(file))),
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

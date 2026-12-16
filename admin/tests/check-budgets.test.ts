// `scripts/check-budgets.mjs` on a small build output in a temporary directory: every chunk a
// budget measures must be a key of the manifest, or the script fails instead of measuring less.

import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, expect, test } from "vitest";

const SCRIPT = fileURLToPath(new URL("../scripts/check-budgets.mjs", import.meta.url));

/** The keys the budgets name: the entry, the active locale, B1's and B2's views and B3's chunk. */
const MEASURED = [
  "src/main.tsx",
  "src/i18n/locales/en.json",
  "src/routes/auth.login.tsx",
  "src/routes/panel.tree.tsx",
  "src/routes/panel.list.tsx",
  "src/richtext/RichTextEditor.tsx",
  "src/app/Chrome.tsx",
];

const dirs: string[] = [];
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/** A build output whose manifest holds the given keys, each a small JavaScript file. */
function dist(keys: readonly string[]): string {
  const dir = mkdtempSync(join(tmpdir(), "oxleaf-budgets-"));
  dirs.push(dir);
  mkdirSync(join(dir, "assets"));
  const manifest: Record<string, { file: string; imports?: string[] }> = {};
  keys.forEach((key, index) => {
    const file = `assets/chunk${String(index)}.js`;
    writeFileSync(join(dir, file), "export {};\n");
    manifest[key] = { file };
  });
  writeFileSync(join(dir, "manifest.json"), JSON.stringify(manifest));
  return dir;
}

function run(dir: string): { code: number | null; output: string } {
  const result = spawnSync(process.execPath, [SCRIPT, dir], { encoding: "utf8" });
  return { code: result.status, output: `${result.stdout}${result.stderr}` };
}

test("check-budgets measures B1 to B5 of a build whose manifest holds every measured chunk", () => {
  const result = run(dist(MEASURED));
  expect(result.code).toBe(0);
  for (const budget of ["B1", "B2", "B3", "B4", "B5"])
    expect(result.output).toContain(`${budget} ok`);
});

test("check-budgets fails and names a measured chunk the manifest lacks", () => {
  for (const missing of MEASURED) {
    const result = run(dist(MEASURED.filter((key) => key !== missing)));
    expect(result.code, missing).toBe(1);
    expect(result.output, missing).toContain(missing);
  }
});

test("check-budgets fails on an import the manifest has no entry for", () => {
  const dir = dist(MEASURED);
  const manifestPath = join(dir, "manifest.json");
  writeFileSync(
    manifestPath,
    JSON.stringify({
      ...Object.fromEntries(
        MEASURED.map((key, index) => [key, { file: `assets/chunk${String(index)}.js` }]),
      ),
      "src/main.tsx": { file: "assets/chunk0.js", imports: ["_gone.js"] },
    }),
  );
  const result = run(dir);
  expect(result.code).toBe(1);
  expect(result.output).toContain("_gone.js");
});

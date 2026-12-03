// The admin build of the harness slice: an empty shell.
//
// It writes what the real build (`vite build`, docs/spec/admin-architecture.md 2.4) will write
// into `crates/oxleaf/admin-dist/`, for an admin that has no screen yet: Vite's manifest with the
// one entry `src/main.tsx`, and the entry's file under `assets/`. The directory is emptied
// first and `.gitkeep` is restored, as the real build does. The script needs no installed
// package, so the gate `build` passes before the admin has dependencies.

import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const OUT_DIR = resolve(dirname(fileURLToPath(import.meta.url)), "../../crates/oxleaf/admin-dist");

/** The entry module of the empty shell: it renders nothing. */
const ENTRY_SOURCE = "// The Oxleaf admin has no screen yet.\nexport {};\n";

/**
 * The files of the empty shell, by their path below the output directory.
 *
 * @returns {Map<string, string>}
 */
export function shellFiles() {
  const hash = createHash("sha256").update(ENTRY_SOURCE).digest("hex").slice(0, 8);
  const entryFile = `assets/main-${hash}.js`;
  const manifest = {
    "src/main.tsx": { file: entryFile, name: "main", src: "src/main.tsx", isEntry: true },
  };
  return new Map([
    [".gitkeep", ""],
    ["manifest.json", `${JSON.stringify(manifest, null, 2)}\n`],
    [entryFile, ENTRY_SOURCE],
  ]);
}

/**
 * Empties `outDir` and writes the shell into it.
 *
 * @param {string} outDir
 * @returns {string[]} the paths written, relative to `outDir`
 */
export function buildShell(outDir) {
  mkdirSync(outDir, { recursive: true });
  for (const name of readdirSync(outDir)) {
    rmSync(join(outDir, name), { recursive: true, force: true });
  }
  const files = shellFiles();
  for (const [path, content] of files) {
    const target = join(outDir, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
  }
  return [...files.keys()];
}

if (process.argv[1] !== undefined && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const written = buildShell(OUT_DIR);
  console.log(`admin: empty shell written to ${OUT_DIR} (${written.join(", ")})`);
}

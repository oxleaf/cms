import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

const here = fileURLToPath(new URL(".", import.meta.url));
/** The brand files of the repository; the admin keeps no copy of them. */
const BRAND = resolve(here, "../docs/brand");
const OUT_DIR = resolve(here, "../crates/oxleaf/admin-dist");

/** The router and data source this build is made for: TanStack Router and Query over R4. */
const OUTCOME = "spa";
const LOCALES = ["en", "nl"];

/**
 * Emits the three favicon files of the brand as hashed assets and writes `build.json`, which
 * records them with the outcome, the locales and the build time.
 */
function oxleafIcons(): Plugin {
  const files = [
    { key: "svg", name: "favicon.svg" },
    { key: "png32", name: "favicon-32.png" },
    { key: "png16", name: "favicon-16.png" },
  ] as const;
  const references = new Map<string, string>();
  return {
    name: "oxleaf-icons",
    apply: "build",
    buildStart() {
      for (const file of files) {
        const id = this.emitFile({
          type: "asset",
          name: file.name,
          source: readFileSync(join(BRAND, file.name)),
        });
        references.set(file.key, id);
      }
    },
    generateBundle() {
      const icons: Record<string, string> = {};
      for (const file of files) {
        icons[file.key] = this.getFileName(references.get(file.key) ?? "");
      }
      this.emitFile({
        type: "asset",
        fileName: "build.json",
        source: `${JSON.stringify(
          { outcome: OUTCOME, locales: LOCALES, built_at: new Date().toISOString(), icons },
          null,
          2,
        )}\n`,
      });
    },
  };
}

/** Every file below `dir`, as absolute paths. */
function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

/**
 * Writes a gzip (level 9) and a Brotli (quality 11) sibling next to every `.js`, `.css`, `.svg`
 * and `.json` file under `assets/`, and restores `.gitkeep`, which the emptied output lost.
 */
function oxleafPrecompress(): Plugin {
  return {
    name: "oxleaf-precompress",
    apply: "build",
    closeBundle() {
      for (const path of walk(join(OUT_DIR, "assets"))) {
        if (!/\.(js|css|svg|json)$/.test(path)) continue;
        const bytes = readFileSync(path);
        writeFileSync(`${path}.gz`, gzipSync(bytes, { level: 9 }));
        writeFileSync(
          `${path}.br`,
          brotliCompressSync(bytes, { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } }),
        );
      }
      writeFileSync(join(OUT_DIR, ".gitkeep"), "");
    },
  };
}

export default defineConfig({
  base: "/admin/_static/",
  plugins: [react(), tailwindcss(), oxleafIcons(), oxleafPrecompress()],
  resolve: {
    alias: { "@brand": BRAND },
  },
  build: {
    outDir: OUT_DIR,
    emptyOutDir: true,
    manifest: "manifest.json",
    sourcemap: false,
    target: "es2022",
    assetsInlineLimit: 0,
    assetsDir: "assets",
    rollupOptions: {
      input: "src/main.tsx",
      output: {
        entryFileNames: "assets/[name]-[hash].js",
        chunkFileNames: "assets/[name]-[hash].js",
        assetFileNames: "assets/[name]-[hash][extname]",
      },
    },
  },
});

import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

// When the gate `vitest` sets OXLEAF_HARNESS_REPORTS, the JSON report goes to
// vitest-packages-react.json in that directory.
const reports = process.env["OXLEAF_HARNESS_REPORTS"];
const path = (relative: string) => fileURLToPath(new URL(relative, import.meta.url));

export default defineConfig({
  resolve: {
    alias: [
      { find: /^@oxleaf\/react\/inertia$/, replacement: path("./src/inertia/index.ts") },
      { find: /^@oxleaf\/react$/, replacement: path("./src/index.ts") },
      // The parity check renders the Vue counterparts of the fixture components.
      { find: /^@oxleaf\/vue$/, replacement: path("../vue/src/index.ts") },
      { find: /^@oxleaf\/core$/, replacement: path("../core/src/index.ts") },
    ],
  },
  oxc: { jsx: { runtime: "automatic" } },
  test: {
    include: ["test/**/*.test.ts", "test/**/*.test.tsx"],
    environment: "node",
    setupFiles: ["test/setup.ts"],
    // The Inertia adapter initialises its router once per module instance; the Inertia tests load
    // a fresh instance per test, which needs the adapter and its core to go through Vite.
    server: { deps: { inline: [/@inertiajs\//] } },
    reporters: reports
      ? ["default", ["json", { outputFile: join(reports, "vitest-packages-react.json") }]]
      : ["default"],
  },
});

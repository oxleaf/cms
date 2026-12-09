import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

// When the gate `vitest` sets OXLEAF_HARNESS_REPORTS, the JSON report goes to
// vitest-packages-vue.json in that directory.
const reports = process.env["OXLEAF_HARNESS_REPORTS"];
const path = (relative: string) => fileURLToPath(new URL(relative, import.meta.url));

export default defineConfig({
  resolve: {
    alias: [
      { find: /^@oxleaf\/vue\/inertia$/, replacement: path("./src/inertia/index.ts") },
      { find: /^@oxleaf\/vue$/, replacement: path("./src/index.ts") },
      { find: /^@oxleaf\/core$/, replacement: path("../core/src/index.ts") },
    ],
  },
  test: {
    include: ["test/**/*.test.ts"],
    environment: "node",
    reporters: reports
      ? ["default", ["json", { outputFile: join(reports, "vitest-packages-vue.json") }]]
      : ["default"],
  },
});

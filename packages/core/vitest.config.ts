import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { defineConfig } from "vitest/config";

// When the gate `vitest` sets OXLEAF_HARNESS_REPORTS, the JSON report goes to
// vitest-packages-core.json in that directory.
const reports = process.env["OXLEAF_HARNESS_REPORTS"];

export default defineConfig({
  resolve: {
    alias: { "@oxleaf/core": fileURLToPath(new URL("./src/index.ts", import.meta.url)) },
  },
  test: {
    include: ["test/**/*.test.ts"],
    environment: "node",
    typecheck: {
      enabled: true,
      include: ["test/**/*.test-d.ts"],
      tsconfig: "./tsconfig.test.json",
    },
    reporters: reports
      ? ["default", ["json", { outputFile: join(reports, "vitest-packages-core.json") }]]
      : ["default"],
  },
});

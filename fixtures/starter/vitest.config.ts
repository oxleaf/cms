import { join } from "node:path";
import { defineConfig } from "vitest/config";

// When OXLEAF_HARNESS_REPORTS names a directory, the results are also written there as JSON.
const reports = process.env["OXLEAF_HARNESS_REPORTS"];

export default defineConfig({
  test: {
    include: ["resources/js/**/*.test.ts"],
    reporters: reports
      ? ["default", ["json", { outputFile: join(reports, "vitest-fixtures-starter.json") }]]
      : ["default"],
  },
});

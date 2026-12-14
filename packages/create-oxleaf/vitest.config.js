import { join } from "node:path";
import { defineConfig } from "vitest/config";

const reports = process.env.OXLEAF_HARNESS_REPORTS;

export default defineConfig({
  test: {
    reporters: reports
      ? ["default", ["json", { outputFile: join(reports, "vitest-packages-create-oxleaf.json") }]]
      : ["default"],
  },
});

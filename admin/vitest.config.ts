import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { playwright } from "@vitest/browser-playwright";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// When the gate `vitest` sets OXLEAF_HARNESS_REPORTS, the JSON report goes to vitest-admin.json
// in that directory.
const reports = process.env["OXLEAF_HARNESS_REPORTS"];

export default defineConfig({
  resolve: {
    alias: { "@brand": resolve(fileURLToPath(new URL(".", import.meta.url)), "../docs/brand") },
  },
  test: {
    reporters: reports
      ? ["default", ["json", { outputFile: join(reports, "vitest-admin.json") }]]
      : ["default"],
    projects: [
      {
        extends: true,
        test: {
          name: "unit",
          environment: "node",
          include: ["src/**/*.test.ts", "tests/**/*.test.ts"],
          setupFiles: ["tests/setup.unit.ts"],
        },
      },
      {
        extends: true,
        plugins: [react()],
        // Prebundled before the first test, so no dependency is optimized again in the middle of a
        // run (which would load a second copy of React).
        optimizeDeps: {
          include: [
            "react",
            "react-dom",
            "react-dom/client",
            "react/jsx-runtime",
            "react/jsx-dev-runtime",
            "@testing-library/react",
            "@testing-library/user-event",
            "intl-messageformat",
            "clsx",
            "lucide-react",
            "@base-ui/react/alert-dialog",
            "@base-ui/react/checkbox",
            "@base-ui/react/combobox",
            "@base-ui/react/dialog",
            "@base-ui/react/menu",
            "@base-ui/react/popover",
            "@base-ui/react/progress",
            "@base-ui/react/radio",
            "@base-ui/react/radio-group",
            "@base-ui/react/select",
            "@base-ui/react/switch",
            "@base-ui/react/tabs",
            "@base-ui/react/toast",
            "@base-ui/react/tooltip",
            "@tanstack/react-form",
            "@tanstack/react-query",
            "@tanstack/react-router",
            "@dnd-kit/core",
            "@dnd-kit/sortable",
            "@dnd-kit/utilities",
            "@tiptap/core",
            "@tiptap/react",
            "@tiptap/extension-blockquote",
            "@tiptap/extension-bold",
            "@tiptap/extension-document",
            "@tiptap/extension-hard-break",
            "@tiptap/extension-heading",
            "@tiptap/extension-italic",
            "@tiptap/extension-list",
            "@tiptap/extension-paragraph",
            "@tiptap/extension-text",
            "@tiptap/extensions",
          ],
        },
        test: {
          name: "dom",
          include: ["src/**/*.dom.test.tsx"],
          browser: {
            enabled: true,
            headless: true,
            screenshotFailures: false,
            provider: playwright(),
            // The width of the end-to-end tests: the default of 414 px is a phone.
            viewport: { width: 1440, height: 900 },
            instances: [{ browser: "chromium" }],
          },
        },
      },
    ],
  },
});

// The Playwright suite of the admin.
//
// Chromium is the only browser. The projects differ in the fixture app they run against:
//
// | Project       | App           | Seed                         | Base port | SSR sidecar |
// | inertia-vue   | starter       | ux                           | 4100      | yes         |
// | inertia-react | inertia-react | ux                           | 4200      | no          |
// | minijinja     | minijinja     | ux                           | 4300      | no          |
// | starter-seed  | starter       | starter                      | 4400      | yes         |
// | extension     | minijinja     | ux, with the extension Shop  | 4600      | no          |
// | follow        | starter       | ux, registration ux-follow   | 4700      | no          |
//
// The React starter runs in playwright.renderers.config.ts. Its SSR sidecar uses the same
// framework port as the Vue starter.
//
// A gate that runs the suite sends Playwright's JSON report to its own file through the
// reporter's environment variable; `outputFile` below is the default.

import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: ".",
  outputDir: "../../target/harness/e2e/results",
  fullyParallel: true,
  forbidOnly: true,
  retries: 0,
  workers: 4,
  timeout: 30_000,
  expect: { timeout: 5_000 },
  reporter: [["list"], ["json", { outputFile: "../../target/harness/reports/e2e.json" }]],
  globalSetup: "./global-setup.ts",
  use: {
    browserName: "chromium",
    locale: "en-GB",
    timezoneId: "Europe/Amsterdam",
    viewport: { width: 1440, height: 900 }, // 1024×768 for a test tagged @narrow (fixture.ts)
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
    video: "off",
  },
  projects: [
    {
      name: "inertia-vue",
      testIgnore: /starter\.spec\.ts/,
      grepInvert: /@minijinja|@extension|@follow/,
    },
    { name: "inertia-react", testIgnore: /starter\.spec\.ts/, grep: /@renderer/ },
    { name: "minijinja", testIgnore: /starter\.spec\.ts/, grep: /@minijinja/ },
    { name: "starter-seed", testMatch: /starter\.spec\.ts/ },
    { name: "extension", testIgnore: /starter\.spec\.ts/, grep: /@extension/ },
    { name: "follow", testIgnore: /starter\.spec\.ts/, grep: /@follow/ },
  ],
});

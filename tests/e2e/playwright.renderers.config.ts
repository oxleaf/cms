// The React starter uses its own SSR bundle on the framework's single sidecar port.
import { defineConfig } from "@playwright/test";
import shared from "./playwright.config.ts";

export default defineConfig({
  ...shared,
  projects: [
    ...(shared.projects ?? []).filter(
      ({ name }) => name === "inertia-react" || name === "minijinja",
    ),
    { name: "starter-react", testMatch: /starter\.spec\.ts/ },
  ],
});

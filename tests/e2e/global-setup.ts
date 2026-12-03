// Global setup of the Playwright suite (docs/spec/harness.md 6.3): for every selected project
// it builds the template `target/harness/e2e/<project>/template/` (a migrated and seeded SQLite
// database and its asset directory) and, for a project with an SSR sidecar, starts the sidecar.
//
// The fixture apps are skeletons until their own slices, so no template can be built yet. Until
// then a run that selects a project stops here instead of running tests against nothing.

import type { FullConfig } from "@playwright/test";

export default async function globalSetup(config: FullConfig): Promise<void> {
  const projects = config.projects.map((project) => project.name);
  if (projects.length === 0) return;
  throw new Error(
    `tests/e2e/global-setup.ts cannot build the template of ${projects.join(", ")} yet: ` +
      "the per-project templates of docs/spec/harness.md 6.3 arrive with the fixture apps",
  );
}

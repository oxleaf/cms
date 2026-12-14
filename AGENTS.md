# Oxleaf

Oxleaf is a lightweight, agent-first CMS on Laravel Rust. Sites render through Inertia (Vue or
React) or minijinja views. The admin is a React app embedded in the crate. Oxleaf has its own CLI
and a built-in MCP server. [VISION.md](VISION.md) says what Oxleaf is and will not become;
[CONTRIBUTING.md](CONTRIBUTING.md) says what a pull request needs.

- **Scope:** bug fixes and performance work are welcome. A new feature needs an issue labelled
  `kind/feature` and `status/accepted` first; other feature pull requests are closed. Add no
  feature, option or dependency that the task does not need.
- **Laravel Rust first:** Oxleaf is a Laravel Rust package, the way a Laravel PHP package builds on
  Laravel rather than plain PHP. Before you write code for routing, middleware, auth, database,
  migrations, validation, rate limits, time, config, console, events, mail or tests, read the
  framework guide for the pinned version (`node .agents/skills/writing-laravel-rust-apps/scripts/docs-path.mjs`
  prints its directory; start at `documentation.md`) and load the matching skill in
  `.agents/skills/`. Use the framework feature where one exists; Oxleaf's own code is for CMS
  semantics. When the framework lacks something a fix needs, say so in the pull request. Where
  general Rust guidance differs from the framework docs, the framework wins.
- **Layout:** `crates/oxleaf` is the CMS and `crates/oxleaf-macros` its derive macros. `admin/` is
  the React admin, built into the crate. `packages/` holds `@oxleaf/core`, `@oxleaf/vue` and
  `@oxleaf/react`. `fixtures/` holds the starter kit and the apps the tests run against, and
  `tests/e2e/` the end-to-end tests.
- **Checks:** run the commands under "Checks" in CONTRIBUTING.md before you push. A bug fix adds a
  test that fails without it.
- **Commits:** Conventional Commits with the area as scope, such as `fix(admin): …`. Write code,
  comments and docs in English.
- **Brand:** the logo, favicons and palette are in `docs/brand/`.

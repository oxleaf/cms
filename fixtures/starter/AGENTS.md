# Laravel for Rust Application

This is a full-stack Laravel for Rust application with Oxleaf and an Inertia + Vue + TypeScript + Tailwind frontend.

## Project Layout

- `src/app.rs` — Application configuration (`Application::configure()`), migrations, auth, providers, routing, and middleware.
- `src/routes/` — Route definitions (`web.rs`).
- `src/http/middleware/` — Application middleware (including `HandleInertiaRequests`).
- `src/models/` — Database models and factories.
- `src/oxleaf.rs`, `src/content/`, `src/seed.rs` — The Oxleaf site: see [Oxleaf](#oxleaf).
- `database/migrations/` — SQL migrations.
- `resources/js/pages/` — Inertia Vue page components.
- `tests/` — Feature and direct component tests (`#[laravel::test]`).

## Commands

- Run tests: `cargo test` (filter by name, e.g. `cargo test folder`)
- Run app commands: `laravel <command>` (e.g. `laravel route:list`, `laravel list`, `laravel migrate`), or `cargo run -- <command>` if the `laravel` CLI is not installed
- Lint Rust: `cargo clippy --all-targets`
- Format Rust: `cargo fmt`
- Typecheck frontend: `npm run typecheck`
- Test frontend: `npm run test`
- Build frontend assets: `npm run build` (or `npm run build:ssr` for SSR)

## Conventions

- Check the installed framework docs first. Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks—use the `writing-laravel-rust-apps` skill to locate and read the exact Markdown docs for the installed `laravel-rust` version.
- Check sibling files before adding new code and match the application's existing patterns. Be disciplined about creating new folders—organize cleanly by domain, keep a model's factory and policy in the same file as the model, and group small sets of events or listeners together rather than splitting every type into its own file.
- Keep handlers lean and resource-oriented, using standard CRUD actions (`index`, `show`, `create`, `store`, `edit`, `update`, `destroy`). When an operation doesn't fit those verbs, create a focused sub-resource handler module rather than adding custom verb functions to an existing resource.
- Write expressive, direct, idiomatic Rust. Favor clear domain names, short cohesive functions, and shallow structure over layers of indirection (no speculative repositories or abstract wrappers). Use comments sparingly—only for a non-obvious *why*, never to narrate what the code does.
- Keep tests straightforward and focused on app behavior. Write HTTP feature tests (`app.get`, `app.post`, etc.) with subsystem fakes (`queue::fake`, `mail::fake`, etc.), and test jobs, listeners, and scheduled logic directly in their own test files. Verify changes with real tests rather than throwaway scripts, and do not test framework behavior itself.

## Skills

Load the relevant skill under `.agents/skills/` when working on these areas:

- `writing-laravel-rust-apps` — Locating version-matched framework docs, application structure, resource handlers, action functions, and Rust style.
- `database-and-models` — Models, typed queries, relationships, forward-only migrations, schema builder, and factories.
- `validation-and-input` — Typed request bodies (`Valid<T>`), query structs (`Query<T>`), authorization hooks, and custom rules.
- `auth-and-authorization` — Session/request authentication, auth pages, `#[policy]` structs, and permission checks.
- `queues-and-workflows` — Queued jobs, durable workflows, events, listeners, and scheduled tasks.
- `testing-laravel-rust-apps` — Writing feature tests, database/factory/seeder setup, faking subsystems, and testing jobs and scheduled code directly.
- `upgrading-laravel-rust` — Upgrading `laravel-rust` to the latest release and applying applicable changes from the bundled `docs/upgrade.md`.
- `oxleaf-content` — The content model in `src/content/` and `src/oxleaf.rs`, schema changes, and changing content through Oxleaf's actions.
- `oxleaf-vue-site` — Pages, blocks, layout, links, images and the site's strings in `resources/js/`.

## Oxleaf

The site's content lives in Oxleaf, a CMS that runs inside this app: the admin is at `/admin`, the MCP server at `/mcp`, and every page of the site is a leaf that Oxleaf renders through the Inertia page of its content type.

- The content model is code: content types, blocks and field groups in `src/content/`, registered with the sites, panels, roles and image transforms in `configure` in `src/oxleaf.rs`. A schema change is made locally and ships with a deploy.
- Content is data: pages, articles, the main menu and the settings are changed through Oxleaf's actions (the generated CLI commands, MCP, the admin), never by writing Oxleaf's tables or by hard-coding them in the frontend.
- `oxleaf:catalogue` lists every action, read and command Oxleaf offers; `--help` shows one command's input.
- After a schema change: `oxleaf:schema:diff` shows what changed and what breaks, `oxleaf:content:migrate` runs the content migrations a breaking change needs, and `oxleaf:types` regenerates `resources/js/types/oxleaf.d.ts`. CI checks that the type file and `database/oxleaf-schema.json` are current.
- A deploy runs, once and in this order: `migrate --force`, `oxleaf:deploy` (pending content migrations, stale indexes, new image derivatives), `queue:restart` and `schedule:interrupt`. `docs/` has the guide per host.
- `cargo run -- db:seed` loads the demo content once, as the first administrator.

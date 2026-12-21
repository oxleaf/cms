# Oxleaf Starter

This [Oxleaf](https://github.com/oxleaf/cms) starter combines a Laravel Rust app with an Inertia Vue site, server-side rendering and Tailwind CSS. It includes a content model with pages, articles, categories, a menu and settings, plus optional demo content. The default setup includes English and Dutch.

## Getting started

If you created this site with `npm create oxleaf`, setup is complete. Start it again with `cargo run`. For frontend development run `npm run dev` in another terminal.

For a fresh clone, install Rust with the toolchain in `rust-toolchain.toml` and Node.js 22.12 or newer. Run the following commands in the project directory.

```
cp .env.example .env
cargo run -- key:generate
npm install
cargo run -- migrate
cargo run -- oxleaf:user --email you@example.com --name "Your Name"
cargo run -- db:seed            # optional demo content
npm run dev                     # in one terminal
cargo run                       # in another; or `laravel dev` for both
```

The first language in `SITES` in `src/oxleaf.rs` uses `http://localhost:8000/`. On a bilingual site the Dutch pages start at `/nl/`. The admin lives at `/admin` and the MCP server at `/mcp`. Sign in to the admin with the user you created.

For PostgreSQL, set `DB_CONNECTION=postgres` and `DATABASE_URL` in `.env` before migrating. If the installer selected SQLite, change the direct `laravel-rust` feature `database-sqlite` in `Cargo.toml` to `database-postgres` when switching databases.

## What is where

- `src/content/` and `src/oxleaf.rs`: the content model, the sites, panels, roles and image transforms. This is code: change it here, check the change with `cargo run -- oxleaf:schema:diff`, and ship it with a deploy.
- `resources/js/` contains the Vue site, with a page per content type in `pages/`, a component per block type in `blocks/` and the layout in `components/`.
- `resources/strings/` contains the site's interface text. Define a key with English `text` and a translator `description` in `en.json`, then translate it in `nl.json`. For a new language, chain `.locale` on `ox.strings` in `src/oxleaf.rs`. Use `const t = useStrings()` and `t("category.empty")` in a component. Run `cargo run -- oxleaf:strings:check` until every key has a translation. Review unused keys by hand.
- `database/oxleaf-schema.json` and `resources/js/types/oxleaf.d.ts`: the schema snapshot and the site's field types, both generated and committed.
- `src/seed.rs`: the demo content behind `db:seed`.
- `tests/site.rs`: an example test of the site.
- [Shared Inertia props](src/http/middleware/handle_inertia_requests.rs) run on site pages and 404s without a session. Read it with `request.session().ok()`. Use explicit `web` routes for signed-in pages and form redirects that need flash messages or validation errors.
- `AGENTS.md` and `.agents/skills/` give coding agents instructions for Oxleaf and Laravel Rust.

Menus, categories, settings and which blocks a page uses are content: editors change them in the admin, agents through MCP or the CLI.

## Add a content type or block

Start with a clean schema diff. Preview either command locally, then remove `--dry-run` to apply it.

```sh
cargo run -- oxleaf:schema:diff
cargo run -- oxleaf:make:content-type NewsItem --dry-run --json
cargo run -- oxleaf:make:block PromoCard --dry-run --json
```

Omit the name and `--json` to get an interactive prompt. `make:content-type` adds a page type
under Page. `make:block` adds a block to the content picker. Each command creates its component,
rebuilds the app and refreshes the schema
snapshot and TypeScript declarations. Review the labels, fields and allowed parents before
committing the changed files. For later field edits, update the Rust model directly and check
`oxleaf:schema:diff` for changes that need a content migration.

## An editable 404 page

Publish a page at `/404` on each site that needs one. In `src/oxleaf.rs`, add the site
handles and their paths to the renderer configuration. Leave out the site's URL prefix.

```rust
.not_found_page("NotFound")
.not_found_leaf("en", "/404")
.not_found_leaf("nl", "/404")
```

A missing URL renders that site's published content with status 404 and `noindex`.
When the leaf is missing or unpublished, the existing `NotFound` component takes over.

## Deploying

- [Laravel Cloud](docs/deploy-laravel-cloud.md)
- [Docker](docs/deploy-docker.md)
- [A server of your own](docs/deploy-vps.md)

The CI workflow in `.github/workflows/ci.yml` checks formatting, lints, tests, the frontend build, the schema snapshot, and the crates for known advisories and unknown sources.

Prefer server-rendered templates to a JavaScript frontend? Run `oxleaf:install --renderer minijinja` in a Laravel Rust app instead; the `minijinja` and `site-c` example apps in the Oxleaf repository show how such a site looks.

## License

MIT, see `LICENSE`.

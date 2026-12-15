# Oxleaf Starter

A website on [Oxleaf](https://github.com/oxleaf/cms): a Laravel Rust app with the Oxleaf CMS, an Inertia Vue site with server-side rendering and Tailwind CSS. It ships an English and a Dutch site, a content model with pages, articles, categories, a menu and settings, and optional demo content.

## Getting started

You need Rust (the toolchain of `rust-toolchain.toml`) and Node. Then:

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

The site answers on `http://localhost:8000/` (English) and `http://localhost:8000/nl/` (Dutch), the admin on `/admin` and the MCP server on `/mcp`. Sign in to the admin with the user you created.

## What is where

- `src/content/` and `src/oxleaf.rs`: the content model, the sites, panels, roles and image transforms. This is code: change it here, check the change with `cargo run -- oxleaf:schema:diff`, and ship it with a deploy.
- `resources/js/`: the Vue site. One page per content type in `pages/`, one component per block type in `blocks/`, the layout in `components/`, and the site's own texts in `strings.ts`.
- `database/oxleaf-schema.json` and `resources/js/types/oxleaf.d.ts`: the schema snapshot and the site's field types, both generated and committed.
- `src/seed.rs`: the demo content behind `db:seed`.
- `tests/site.rs`: an example test of the site.
- [Shared Inertia props](src/http/middleware/handle_inertia_requests.rs) run on site pages and 404s without a session. Read it with `request.session().ok()`. Use explicit `web` routes for signed-in pages and form redirects that need flash messages or validation errors.
- `AGENTS.md` and `.agents/skills/`: instructions for coding agents, with two skills for Oxleaf.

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

## Deploying

- [Laravel Cloud](docs/deploy-laravel-cloud.md)
- [Docker](docs/deploy-docker.md)
- [A server of your own](docs/deploy-vps.md)

The CI workflow in `.github/workflows/ci.yml` checks formatting, lints, tests, the frontend build, the schema snapshot, and the crates for known advisories and unknown sources.

Prefer server-rendered templates to a JavaScript frontend? Run `oxleaf:install --renderer minijinja` in a Laravel Rust app instead; the `minijinja` and `site-c` example apps in the Oxleaf repository show how such a site looks.

## License

MIT, see `LICENSE`.

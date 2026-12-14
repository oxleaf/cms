# Vision

Oxleaf is a lightweight, agent-first CMS for [Laravel Rust](https://crates.io/crates/laravel-rust).
It is free and open source under the MIT license, for anyone who wants to use it. It comes as is:
you use it at your own risk, and there is no support. Oxleaf does not try to do everything; the
maintainers keep its scope small.

This page says what Oxleaf is, and what it is not and will not become. We use it to decide what goes
into Oxleaf.

## What Oxleaf is

- **A package for your app.** You add Oxleaf to a Laravel Rust app like any other crate. The admin
  is embedded in the crate, so there is nothing extra to deploy.
- **Agent-first.** The admin, the CLI and the MCP server use one action layer, with the same
  validation, permissions and audit log. An agent can model content and run a site as well as a
  person can.
- **A content model in code.** Developers declare sites and content types in Rust. They are
  versioned, reviewed and shipped with a deploy.
- **Content for editors.** What editors change in production is content: entries, option lists,
  taxonomies and menus.
- **Your front end.** The core delivers typed content and knows nothing about how a site renders.
  Inertia Vue, Inertia React and minijinja views are adapters on top.
- **Fast and native.** We choose the most native Rust approach and measure it. A small site scales
  to zero on Laravel Cloud: it sleeps while nobody visits, and scheduled content still goes live on
  time.
- **Opinionated.** A clear default beats a setting. Fewer options keep Oxleaf small and fast.
- **Host-neutral.** Laravel Cloud is the reference deploy target, but nothing depends on one host.
- **Extensible in Rust.** An extension is a crate you add and compile in. It brings its own actions,
  permissions, audit entries and admin screens. Its screens are described in Rust and drawn by the
  admin itself.

## What Oxleaf is not

- **A schema editor in production.** Content types change in code, through a deploy. Nobody edits
  the schema on a live site.
- **A plugin store.** There is no runtime installation of plugins. You read an extension, add it to
  `Cargo.toml`, and pin it with `Cargo.lock`.
- **A place for third-party code in the browser.** No extension JavaScript ever runs in the admin.
- **A sandbox.** An extension's Rust code runs on the server with your app's rights. You decide which
  extensions to trust.
- **A general admin builder.** The admin's building blocks serve Oxleaf's own screens and its
  extensions, not any Laravel Rust app.
- **Configurable for every taste.** When an idea fits few sites, it belongs in an extension or in
  your app.

Rust front-end frameworks such as Leptos, Dioxus or Yew get no first-party adapter. They read
content through the Rust query API.

## How decisions are made

The maintainers decide what Oxleaf becomes, and they change this page when that changes. New
features appear on the [roadmap](ROADMAP.md) before they are built. Bug fixes and performance work
are always welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

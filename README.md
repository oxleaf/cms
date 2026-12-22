<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/oxleaf-logo-dark.svg">
    <img src="docs/brand/oxleaf-logo.svg" alt="Oxleaf" width="260">
  </picture>
</p>

<h3 align="center">The agent-first CMS for Laravel Rust.</h3>

<p align="center">
  <a href="https://oxleaf.dev">Website</a> ·
  <a href="ROADMAP.md">Roadmap</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="https://github.com/oxleaf/cms/issues/new">Report an issue</a>
</p>

<p align="center">
  <a href="https://github.com/oxleaf/cms/actions/workflows/ci.yml"><img src="https://github.com/oxleaf/cms/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://crates.io/crates/oxleaf"><img src="https://img.shields.io/crates/v/oxleaf?label=crates.io&color=A9481E" alt="crates.io version"></a>
  <a href="https://www.npmjs.com/package/@oxleaf/core"><img src="https://img.shields.io/npm/v/@oxleaf/core?label=npm&color=A9481E" alt="npm version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-4A2416" alt="MIT license"></a>
</p>

## What Oxleaf is

Oxleaf is a lightweight, agent-first CMS built on [Laravel Rust](https://crates.io/crates/laravel-rust).

- **Agent-first.** A built-in MCP server and a CLI let an AI agent model content and run a site as
  well as a person can.
- **Content model in code.** Sites and content types are declared in Rust, so they are versioned and
  reviewed like the rest of your app.
- **Your front end.** Pages render through Inertia (Vue first, then React) or minijinja views.
- **One crate.** The admin is a React app embedded in the crate, so there is nothing extra to deploy.

## Start a site

```sh
npm create oxleaf@latest my-site
```

You need [Rust](https://rustup.rs), Node.js 22.12 or newer, npm and tar. The installer asks for Vue
or React, the database and the languages, and starts the site with its admin and MCP server.

## Status

Oxleaf is in public beta: the crates `oxleaf` and `oxleaf-macros` are on
[crates.io](https://crates.io/crates/oxleaf), and `@oxleaf/core`, `@oxleaf/vue` and `@oxleaf/react`
on npm. [oxleaf.dev](https://oxleaf.dev) runs on Oxleaf. [ROADMAP.md](ROADMAP.md) lists what the beta
contains and what comes after it, and [VISION.md](VISION.md) what Oxleaf is and will not become.

A new beta can still change APIs, so pin an exact version. The
[release notes](https://github.com/oxleaf/cms/releases) say how to upgrade.

The `0.0.x` packages on crates.io and npm are name placeholders that only print links to the
project.

## Contributing

Bug fixes and performance improvements are welcome. A pull request for a new feature without prior
agreement is closed. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and
[report a bug or a performance problem](https://github.com/oxleaf/cms/issues/new/choose) with one of
the issue forms. Security problems go through a private report: see [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)

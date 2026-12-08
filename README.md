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
  <a href="https://crates.io/crates/oxleaf"><img src="https://img.shields.io/crates/v/oxleaf?label=crates.io&color=A9481E" alt="crates.io version"></a>
  <a href="https://www.npmjs.com/package/oxleaf"><img src="https://img.shields.io/npm/v/oxleaf?color=A9481E" alt="npm version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-4A2416" alt="MIT license"></a>
</p>

> [!WARNING]
> **Oxleaf is under construction.** There is no usable release yet. The code changes daily, APIs and
> data formats break without notice, and nothing here is ready for production. Follow
> [oxleaf.dev](https://oxleaf.dev) for the beta.

## What Oxleaf is

Oxleaf is a lightweight, agent-first CMS built on [Laravel Rust](https://crates.io/crates/laravel-rust).

- **Agent-first.** A built-in MCP server and a CLI let an AI agent model content and run a site as
  well as a person can.
- **Content model in code.** Sites and content types are declared in Rust, so they are versioned and
  reviewed like the rest of your app.
- **Your front end.** Pages render through Inertia (Vue first, then React) or minijinja views.
- **One crate.** The admin is a React app embedded in the crate, so there is nothing extra to deploy.

## Status

Oxleaf is being built toward a first beta. [ROADMAP.md](ROADMAP.md) lists what the beta contains and
the order it is built in.

The `0.0.x` packages on [crates.io](https://crates.io/crates/oxleaf) and
[npm](https://www.npmjs.com/package/oxleaf) only print their version and links to the project. The CMS
itself arrives with `0.1`.

## Contributing

**Contributions are not accepted yet.** While the foundations are being built, pull requests are
limited to the maintainers. You are welcome to
[open an issue](https://github.com/oxleaf/cms/issues) with a question or an idea. See
[CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)

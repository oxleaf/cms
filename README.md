<p align="center">
  <img src=".github/assets/readme-banner.png" alt="Oxleaf: a lightweight, agent-first CMS for Laravel Rust" width="100%">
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

Oxleaf is being designed and built toward a first beta. The decisions live in
[`docs/brainstorm.md`](docs/brainstorm.md) and the specs in [`docs/spec/`](docs/spec/).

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

# oxleaf

Oxleaf is a lightweight, agent-first CMS for [Laravel Rust](https://laravel.com/rust). A site is a
Laravel Rust app that depends on this crate, describes its content model, sites, panels and roles
in code, and switches Oxleaf on with one service provider and the registration of Oxleaf's guard:

```rust
// src/app.rs
Application::configure()
    .with_providers(|providers| {
        providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure));
    })
    .with_auth(|auth, _| oxleaf::auth::register_guard(auth))
```

Sites render through Inertia (cargo feature `inertia`) or minijinja views (cargo feature
`minijinja`). The admin is embedded in the crate. Every write goes through one action layer that
the admin, the `oxleaf:` commands and the built-in MCP server share.

## Cargo features

| Feature     | Enables                                  | Default |
| ----------- | ---------------------------------------- | ------- |
| `postgres`  | The Postgres storage implementation      | yes     |
| `sqlite`    | The SQLite storage implementation        | yes     |
| `mcp`       | The MCP server                           | yes     |
| `inertia`   | The Inertia renderer adapter             | no      |
| `minijinja` | The minijinja renderer adapter           | no      |
| `testing`   | The test kit and the test-mode endpoints | no      |

## License

MIT

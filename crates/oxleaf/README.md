# oxleaf

Oxleaf is a lightweight, agent-first CMS for [Laravel Rust](https://laravel.com/rust). A site is a
Laravel Rust app that depends on this crate, describes its content model, sites, panels and roles
in code, and switches Oxleaf on with one service provider:

```rust
// src/app.rs
Application::configure()
    .with_providers(|providers| {
        providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure));
    })
```

Sites render through Inertia (cargo feature `inertia`) or minijinja views (cargo feature
`minijinja`). The admin is embedded in the crate. Every write goes through one action layer that
the admin, the `oxleaf:` commands and the built-in MCP server share.

## Crawler rules

Oxleaf serves `/robots.txt` at the root of each site host. In production the file lists
every sitemap on that host and disallows `/admin` and `/mcp` on a shared admin host.
To add rules, import `oxleaf::prelude::*` and configure the site in `src/oxleaf.rs`.

```rust
group.site("nl", |site| {
    site.locale("nl").prefix("/nl").robots(
        RobotsRules::new()
            .disallow("/*?p=*")
            .disallow_for("CatalogBot", "/archive/")
            .block_ai_training(),
    )
});
```

Paths are relative to the site, so the archive rule above targets `/nl/archive/`.
Rules on a site without a prefix can affect every site on that host. The optional
training preset asks GPTBot, ClaudeBot, Google-Extended and CCBot to skip the site.
Dedicated search bots keep their usual access. Google-Extended also covers some
grounding outside Search. CCBot supplies the shared Common Crawl dataset.

Outside `APP_ENV=production`, the file omits sitemaps and lets crawlers read the
`X-Robots-Tag: noindex, nofollow` response header. Page props also carry
`seo.robots = "noindex"`. Crawlers can ignore these instructions. Put private staging
sites behind authentication.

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

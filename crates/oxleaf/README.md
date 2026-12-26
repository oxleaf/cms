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

## Generate a content type or block

Run these commands in a local starter or a standard `oxleaf:install` app. Omit `--dry-run`
to write the listed files and rebuild the snapshot and, for Inertia, the TypeScript declarations.

```sh
cargo run -- oxleaf:make:content-type NewsItem --dry-run --json
cargo run -- oxleaf:make:block PromoCard --dry-run --json
```

Omit the name and `--json` to enter the name interactively. The type becomes a child of Page.
The block joins PageBlock. After a bare Inertia install,
pass the `blocks` export from `resources/js/blocks.ts` to `oxleafInertia({ blocks })` in Vue
or `<OxleafInertia blocks={blocks} …>` in React in both client and SSR setup. The starters
already do this.

For a custom layout, pass `--standalone` to either command. These examples preview both
file paths and the manual registration steps.

```sh
cargo run -- oxleaf:make:content-type NewsItem --standalone --dry-run --json
cargo run -- oxleaf:make:block PromoCard --standalone --dry-run
```

Omit `--dry-run` to create a Rust module in `src/content/` and a matching template in
`resources/views/` or component in `resources/js/`. The app's registered renderer determines
which to use. For Inertia, list exactly one of `vue` and `react` in `package.json`.
A standalone content type starts with a title. A block starts with a rich text body.
The command refuses to overwrite either file. Follow the printed steps (`manual_steps` in JSON) to register the model,
connect its renderer and regenerate the snapshot and any TypeScript declarations.

## Site interface text

Keep interface labels in JSON alongside the site code. Define each key in the source
file, here `resources/strings/en.json`. Use dot-separated names in lower snake case and
describe where the visitor sees the text.

```json
{
  "cart.items": {
    "text": "{name}, you have {n, plural, =0 {no items} one {# item} other {# items}}.",
    "description": "Basket summary next to the checkout button."
  }
}
```

Translate the same keys in `resources/strings/nl.json`.

```json
{
  "cart.items": "{name}, je hebt {n, plural, =0 {geen artikelen} one {# artikel} other {# artikelen}}."
}
```

Register the source file once in `src/oxleaf.rs`. Chain `.locale` for each translation.
The compiler embeds the files in the application.

```rust
ox.strings("en", include_str!("../resources/strings/en.json"))
    .locale("nl", include_str!("../resources/strings/nl.json"));
```

In Vue or React, import `useStrings` from `@oxleaf/vue` or `@oxleaf/react`. Call
`const t = useStrings()` during setup or render and use `t("cart.items", { name, n })`.
In MiniJinja use `{{ oxleaf_t("cart.items", name=name, n=n) }}`. Both render ordinary
text. Messages support named arguments, `select` and cardinal `plural`. Include `other` in
every choice and all plural categories for the message's locale. Exact counts like `=0`
take precedence. Use `#` for the count. Invalid messages and mismatched arguments stop
the app at boot.

Run `cargo run -- oxleaf:strings:check`. Resolve every missing translation and unknown
key until the command exits with 0. Either problem gives exit code 10. Review unused
keys by hand. `oxleaf:strings:extract` lists literal calls in Vue, TSX and template
files under `resources/`, so dynamic keys can appear unused.

### Site overrides and fallbacks

Add a site-specific file with `.site("shop-nl", include_str!("../resources/strings/shop-nl.json"))`.
Each key uses the first available value from the site override, exact locale, base language,
the group's first site locale and the source. Call `.fallbacks("shop-nl", ["de", "fr"])` to
replace the two middle fallback steps. An empty string falls through. Use `{"empty": true}`
to display nothing deliberately. An optional `editable` flag on the source entry is metadata
only. Production never writes these files.

To see the strings missing for one site, use
`cargo run -- oxleaf:strings:missing --site shop-nl --as editor@example.org` or the read-only MCP
tool `strings_missing`. Both return translator context and fallback details in pages of 50.

## Edit a list as a table

Editors fill in a `List<G>` as cards that fold open. For short rows, such as specifications or
opening hours, `table` gives a table with a row per item and a column per field:

```rust
#[derive(FieldGroup)]
pub struct Spec {
    #[field(required, max = 60)]
    pub label: String,
    pub value: String,
}

#[derive(ContentType)]
pub struct Product {
    pub title: String,
    #[field(table, max = 50)]
    pub specs: List<Spec>,
}
```

The group may hold single-line text, numbers, switches, dates, email addresses and selects of one
option; any other field is a compile error. All rows are open at once, so give the list a `max`
and keep cards for long lists. Only the editor changes: the stored values and what
your templates get stay the same, so you can turn `table` on or off without a migration.

## Resolve a video

Declare a video field as `pub video: Option<Embed>`. To allow videos in a rich text field, add
`#[field(allow(embed))]`. In the admin, editors paste a link and Oxleaf fetches the details.

In the CLI and over MCP, resolve the original YouTube or Vimeo URL before adding it. Use the
full link for an unlisted Vimeo video.

```sh
cargo run -- oxleaf:embed:resolve --url 'https://youtu.be/dQw4w9WgXcQ?t=90' --as editor@example.org
```

The admin read and MCP tool `embed_resolve` take the same `url`. You need permission to edit
or translate. The result includes a suggested title, aspect ratio, duration when available
and fetch time. Save the original URL to retain the start offset. Set `title`, `caption` or
`start` yourself, or supply an image asset ID in `poster`, if needed.

```json
{
  "video": { "url": "https://youtu.be/dQw4w9WgXcQ?t=90", "title": "Launch" }
}
```

In rich text, the same members are the attributes of a node of its own:

```json
{ "type": "embed", "attrs": { "url": "https://youtu.be/dQw4w9WgXcQ?t=90", "title": "Launch" } }
```

Resolution caches metadata for 24 hours. An unresolved video can be saved offline as
`pending`. Saving and rendering never contact the provider. To refresh, resolve the URL
again and save the field. A custom poster survives a refresh; a `poster` of `null` gives the
provider's image back.

For automatic posters, use a shared cache and run a queue worker. With `assets.upload`,
saving a resolved video queues a copy of the thumbnail into the asset library. The worker
updates the working draft and its version. Read the latest version before publishing.
With `QUEUE_CONNECTION=sync`, use `cargo run -- queue:work database` for poster imports.

## Show a video

The player shows the poster, the title and a play button. It contacts YouTube or Vimeo only
after the visitor presses play. YouTube videos play from `youtube-nocookie.com`.

```vue
<OxleafEmbed :embed="leaf.fields.video" transform="card" sizes="100vw" />
```

```tsx
<OxleafEmbed embed={leaf.fields.video} transform="card" sizes="100vw" />
```

```jinja
{{ oxleaf_embed(fields.video, transform="card", sizes="100vw") }}
```

Import `OxleafEmbed` from `@oxleaf/vue` or `@oxleaf/react`. The player does not show the
caption: place `video.caption` where your design needs it.

A video in rich text needs no code: `RichText` and `oxleaf_richtext` render the same player, in
a `figure` with a `figcaption` when the video has a caption. Its poster uses the transform of
the text's images. For other markup, map the node type `embed` to a component of your own.

To ask for consent first, pass `embedConsent` to `oxleafInertia`, `OxleafInertia`,
`createOxleaf` or `OxleafProvider`, or `consent` to one player. The function gets the video
and returns `true`, or a promise of it, to load the player.

```ts
oxleafInertia({ embedConsent: () => cookieBanner.ask("video") });
```

In a template, pass `consent_url` until the visitor agreed. Play then opens that page:

```jinja
{{ oxleaf_embed(fields.video, consent_url="/cookies") }}
{{ fields.body|oxleaf_richtext(consent_url="/cookies") }}
```

### Content Security Policy

Oxleaf sets no policy of its own for frames. When the site has a `Content-Security-Policy` that
limits them, with `frame-src`, `child-src` or `default-src`, and a content type, block or field
group has an `Embed` field or a rich text field that allows videos, Oxleaf adds the two players
to it on every page. This covers a policy set by the renderer or by a middleware you append to the `web` group.

A policy that a global middleware sets is not changed. Add `https://www.youtube-nocookie.com`
and `https://player.vimeo.com` to its `frame-src` yourself.

## Link to a leaf route

Routes without captures appear in the sitemap of each site that serves them. For a route
with captures, list only the concrete combinations that should be indexed. The sitemap
does not run page handlers. Use `exclude_from_sitemap()` to keep a route out.

```rust
ox.renderer(renderer).routes("listing", |routes| {
    let _ = routes.route("page", "p{page:int}")
        .locale("nl", "pagina/{page:int}")
        .sitemap_params(serde_json::json!({ "page": 2 }));
    let _ = routes.route("print", "print").exclude_from_sitemap();
});
```

Import `routeHref` from `@oxleaf/core`, `@oxleaf/vue` or `@oxleaf/react`.
For a listing at `/nl/nieuws`, `routeHref(leaf, "page", { page: 2 })` returns
`/nl/nieuws/pagina/2`. An unknown route or invalid parameter returns `null`.
Pass integer values above `Number.MAX_SAFE_INTEGER` as decimal strings.

A child page takes precedence over a route at the same path. The child's URL section
warns editors and `leaf_get` names the route in `route_clash` when the saved slug
matches a literal route on a parent the reader can view.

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

# Roadmap

Oxleaf `0.1.0-alpha` is out, and [oxleaf.dev](https://oxleaf.dev) runs on it. Next is the first
beta. This page sums up what the beta contains and the order in which it is built. It describes
the plan, not dates.

## The beta

**In the beta:**

- The CMS core: leaves (Oxleaf's entries), blocks, panels, assets and a trash with restore.
- Drafts, revisions, publishing and scheduled publishing.
- Multilingual content and multisite, with site groups. A site can follow another site of its
  group: new blocks and edits arrive there as a draft, and translations and local changes stay.
- An admin in English and Dutch, with live preview beside the form.
- Site renderers: Inertia Vue, Inertia React and minijinja views. Starter kits for Vue and React,
  and `npm create oxleaf` to start a site with one command.
- Built in: rich text, an asset library with image transforms, links to pages, anchors and assets,
  SEO fields with a sitemap and robots.txt per site, redirects and admin search.
- Your site's own interface texts per language, for every renderer.
- Records that belong to a page, such as the variants of a product: children of the page without a
  URL of their own, which move and go to the trash with it.
- Routes on a page: extra paths such as pagination or a quote form, and page logic that can
  redirect or answer not found, with the same caching and preview as any page.
- Video from YouTube and Vimeo, as a field and in rich text, with a player that contacts the
  provider only after a click.
- Batched reads for pages that show many records, such as the variants of every product on an
  overview, with query counts that tests keep in check.
- A table editor for repeatable rows, and fields for colours, countries and prices.
- A CLI and an MCP server that use the same actions, validation, permissions and audit log as the
  admin. Developers can scaffold a content type or block locally with `oxleaf:make:content-type`
  and `oxleaf:make:block`.
- Extensions: Rust crates you add and compile in, which bring their own actions, permissions,
  audit entries and admin screens. Admin screens are described in Rust and drawn by the admin
  itself, so no extension code runs in the browser.
- A small site scales to zero on Laravel Cloud: it sleeps while nobody visits, and scheduled
  content still goes live on time. Public pages set no session cookie.

**After the beta:** developer guides and a documentation site, forms with spam protection,
approval workflows beyond draft and publish, a public headless read API, private assets, extension
field types, video transcoding and a global `oxleaf` binary.

## Build order

The backend comes first: every capability works through the CLI and MCP before the admin gets a
screen for it.

|     | Milestone                 | What it adds                                                                                                                                                                                                                                                                                                                                                                                                                    |
| --- | ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ✅  | **Foundations**           | Workspace, test harness, and the experiment that settled how Inertia renders                                                                                                                                                                                                                                                                                                                                                    |
| ✅  | **Content core**          | ✅ Sites and content types declared in code · ✅ documents with validated field values and rich text · ✅ storage on Postgres and SQLite · ✅ users, roles and permissions · ✅ the action layer with audit log, CLI and test mode · ✅ agent tokens and MCP · ✅ leaves and their place in the tree · ✅ revisions and concurrency · ✅ query API and search · ✅ schema evolution and generated types                         |
| ✅  | **Assets and publishing** | Asset library, image transforms and formats, the extension API (actions, reads, permissions and audit entries of other crates), publishing and scheduling, localizations, shared fields and translation                                                                                                                                                                                                                         |
| ✅  | **Site delivery**         | Delivery core; redirects, SEO and sitemaps; Inertia Vue, the frontend packages and the starter kit; deploy and hosting; trash; benchmarks                                                                                                                                                                                                                                                                                       |
| ✅  | **Admin**                 | Sign-in, panels and navigation, the edit screen and field types, blocks and relations, publishing and revisions, the asset library, live preview, admin screens described in Rust (for extensions, and the users, tokens, audit log, redirects and trash screens), search and the command palette                                                                                                                               |
| ✅  | **Renderers and quality** | Inertia React, minijinja views, and the admin's accessibility, responsive layout and performance budgets                                                                                                                                                                                                                                                                                                                        |
| ✅  | **Alpha**                 | `0.1.0-alpha` on crates.io and npm, the admin in its new design, and oxleaf.dev running on Oxleaf                                                                                                                                                                                                                                                                                                                               |
|     | **Beta**                  | ✅ Cookie-free public pages · ✅ scheduled publishing across processes · ✅ links, robots.txt and site texts · ✅ the local generators · ✅ the rest of the admin's new design · ✅ records that belong to a page · ✅ routes on a page · ✅ batched reads · ✅ video fields and posters · video player and editor · tables, colours, countries and prices · the React starter and `npm create oxleaf` · the first beta release |

Follow [oxleaf.dev](https://oxleaf.dev) for news.

---
name: oxleaf-content
description: Scaffold an Oxleaf content type or block, change a schema or migration, or create, edit and publish content through actions.
---

# Oxleaf content

Choose the branch that owns the change. A new field is a schema change. Filling a field on an existing page is a content edit.

## Change the model locally

1. Check the existing model in `src/content/` and run `cargo run -- oxleaf:schema:diff`. Account for any pending changes before generating files.
2. For a new type or block, preview the matching command. Replace the example name, review every listed path, then repeat without `--dry-run` to apply.

   ```sh
   cargo run -- oxleaf:make:content-type NewsItem --dry-run --json
   cargo run -- oxleaf:make:block PromoCard --dry-run --json
   ```

   Verify the new type is registered and allowed under the intended parent, or the new block appears in the intended picker and renderer. For an existing model, edit its Rust declaration directly. Match sibling field rules and tabs. Review the generated singular and plural labels in each admin language. Set `#[label]` and `#[label_plural]` for translations or irregular plurals such as “summaries”. The generators add no panel. To give a type a list of its own in the admin, follow the News panel in `src/oxleaf.rs`: publish a parent page at the path in `from` and exclude that path from the Pages tree, which then hides the pages below it.
3. After custom edits, review `cargo run -- oxleaf:schema:diff` again. Cover each breaking change with a registered content migration. The deploy runs pending migrations through `oxleaf:content:migrate`.
4. Refresh with `cargo run -- oxleaf:schema:snapshot` and `cargo run -- oxleaf:types`. Exit 10 from the snapshot command leaves the previous file intact. Use `--accept-breaking` only after verifying that no stored content needs a migration, for example on a new empty site. The generators record a new type or block at once, so removing one of its generated fields, such as `blocks`, already counts as breaking.
5. Inspect the changes in `database/oxleaf-schema.json` and `resources/js/types/oxleaf.d.ts`. Run `cargo run -- oxleaf:schema:diff --strict`, `cargo run -- oxleaf:types --check` and `cargo test`. Resolve failures before handing off. For renderable changes, follow `oxleaf-vue-site` and verify the new output on a page. The HTML holds the rendered page only with SSR, which `.env` leaves off: run `npm run build:ssr`, then the app with `INERTIA_SSR=true` beside `node bootstrap/ssr/app.js`.

## Field types

| Value | Rust type |
| --- | --- |
| Text, rich text | `String`, `RichText` |
| Number, switch | `Option<i64>` or `Option<f64>`, `bool` |
| Date and time, date, email | `Option<Timestamp>`, `Option<Date>`, `Option<Email>` |
| One or more options of an enum with `#[derive(Options)]` | `Option<Tone>`, `Vec<Tone>` |
| One or more related pages | `Option<Rel<Article>>`, `Vec<Rel<Article>>` |
| One or more files from the asset library | `Option<AssetId>`, `Vec<AssetId>` |
| Link | `Option<Link>` |
| Repeatable group with `#[derive(FieldGroup)]` | `List<MenuItem>` |
| Blocks from a `#[derive(BlockSet)]` enum | `Blocks<PageBlock>` |
| YouTube or Vimeo video | `Option<Embed>` |

`Timestamp` comes from `laravel::time` and `Date` from `laravel::time::civil`; the rest is in `oxleaf::prelude`. Options go in `#[field(...)]`: `required`, `min`, `max`, `multiline`, `default = Tone::Info`, `full` on a relation whose page needs every field of its targets, and `table` on a `List` that editors fill in as a table (its group may then hold only single-line text, number, switch, date, email and one-option fields). A rich text field takes more than its default formatting with `allow(...)`, such as `allow(image, embed, code_block)`; `embed` is a video in the text. The alternative text of an image belongs to the asset, per language, so it needs no field.

## Change content

1. Discover the permitted operation. Run `cargo run -- oxleaf:catalogue` and `cargo run -- <command> --help` for CLI input, or use `tools/list` and `schema_describe` over MCP.
2. Read the target on the intended site. Use its current version for writes. If the version is stale, reread and reconcile the intervening edit before retrying.
3. Dispatch the action with the authorized CLI actor (`--as <email>` or `OXLEAF_TOKEN`) or the scoped MCP token. For the stored form of blocks, rich text and links, follow `src/seed.rs`. A new block needs no `_uid`; Oxleaf adds it. Upload an image with `oxleaf:asset:create --file`, or over MCP: call `upload_url`, send the bytes with one `PUT` to its `url` with `Content-Type` set to its `media_type`, then call `asset_create`. Save as a draft unless publication was requested. Read the result back on the same site and verify the requested fields and publication state.

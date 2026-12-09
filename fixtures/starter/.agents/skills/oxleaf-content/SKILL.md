---
name: oxleaf-content
description: Changes the Oxleaf content model and the content itself. Use when declaring or changing content types, blocks, field groups or options in src/content/ or src/oxleaf.rs, shipping a schema change, or creating, editing or publishing pages, articles, menus or settings.
---

# Oxleaf content model and content

The content model is code; the content is data. A schema change is made here, locally, and ships with a deploy. What editors change in production (pages, menus, categories, settings) is content and never belongs in code.

## Find what Oxleaf offers

Oxleaf's actions, reads and commands come from its registries, so look them up instead of guessing:

- `cargo run -- oxleaf:catalogue` prints every action, read and command as JSON, with each input and output schema.
- `cargo run -- <command> --help` shows one command's input.
- Over MCP, `tools/list` lists the tools the current token may use.
- The `oxleaf` crate's API documentation describes the derives and the registration API.

## Change the content model

1. Declare content types, blocks, field groups and options in `src/content/`, one file per content type, with the derives of `oxleaf::prelude` (`ContentType`, `Block`, `BlockSet`, `FieldGroup`, `Options`). Follow the sibling files for labels in English and Dutch, tabs and field rules.
2. Register a new content type in `configure` in `src/oxleaf.rs`; panels, sites, roles and transforms are declared there too.
3. Run `cargo run -- oxleaf:schema:diff`. It lists every change and says which ones are breaking.
4. A breaking change needs a content migration that rewrites the stored documents; register it in `configure`. `oxleaf:content:migrate` runs pending ones (a deploy runs it for you).
5. Write the new snapshot with `cargo run -- oxleaf:schema:snapshot` and the types of the site with `cargo run -- oxleaf:types`. Both files are committed: `database/oxleaf-schema.json` and `resources/js/types/oxleaf.d.ts`. CI fails while either is out of date.
6. Render a new routable content type with a page of the same name in `resources/js/pages/` and a new block type with a component in `resources/js/blocks/`; see the `oxleaf-vue-site` skill.

## Change content

Content changes go through Oxleaf's actions, which check permissions, validate, keep revisions and write the audit log:

- From the command line: the generated `oxleaf:` commands of the catalogue, acting as a user with `--as <email>`. Pass the input as flags or as one JSON object with `--input`, and read a result as JSON with `--json`.
- From an agent: the MCP server at `/mcp`, with an agent token.
- In the admin at `/admin`.

Oxleaf's tables belong to Oxleaf: read and write content through the actions and reads above, and Oxleaf's query API (`oxleaf::Leaf`) in Rust code.

## Done when

The schema diff shows only the changes you meant, the snapshot and the type file are written, `cargo test` passes, and the site renders the new content.

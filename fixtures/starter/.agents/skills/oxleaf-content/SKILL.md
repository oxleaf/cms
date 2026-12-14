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

   Verify the new type is registered and allowed under the intended parent, or the new block appears in the intended picker and renderer. For an existing model, edit its Rust declaration directly. Match sibling field rules and tabs. Review the generated singular and plural labels in each admin language. Set `#[label]` and `#[label_plural]` for translations or irregular plurals such as “summaries”. Check site and panel registration in `src/oxleaf.rs`.
3. After custom edits, review `cargo run -- oxleaf:schema:diff` again. Cover each breaking change with a registered content migration. The deploy runs pending migrations through `oxleaf:content:migrate`.
4. Refresh with `cargo run -- oxleaf:schema:snapshot` and `cargo run -- oxleaf:types`. Exit 10 from the snapshot command leaves the previous file intact. Use `--accept-breaking` only after verifying that no stored content needs a migration, for example on a new empty site.
5. Inspect the changes in `database/oxleaf-schema.json` and `resources/js/types/oxleaf.d.ts`. Run `cargo run -- oxleaf:schema:diff --strict`, `cargo run -- oxleaf:types --check` and `cargo test`. Resolve failures before handing off. For renderable changes, follow `oxleaf-vue-site` and verify the new output on a page.

## Change content

1. Discover the permitted operation. Run `cargo run -- oxleaf:catalogue` and `cargo run -- <command> --help` for CLI input, or use `tools/list` and `schema_describe` over MCP.
2. Read the target on the intended site. Use its current version for writes. If the version is stale, reread and reconcile the intervening edit before retrying.
3. Dispatch the action with the authorized CLI actor (`--as <email>` or `OXLEAF_TOKEN`) or the scoped MCP token. Save as a draft unless publication was requested. Read the result back on the same site and verify the requested fields and publication state.

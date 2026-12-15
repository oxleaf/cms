//! The `oxleaf:` command surface: the commands generated from the action and read registries, and
//! the commands of the other owners that this crate builds so far: `oxleaf:user`,
//! `oxleaf:index:rebuild`, `oxleaf:storage:stats`, `oxleaf:content:migrate`, `oxleaf:schema:diff`,
//! `oxleaf:schema:snapshot`, `oxleaf:types`, `oxleaf:make:*`, `oxleaf:assets:transforms`, `oxleaf:deploy` and
//! `oxleaf:catalogue`, and, with the cargo feature `testing`, the fixture commands.
//!
//! This module is the place for console and argument types: the action layer names none. The one
//! other command, `oxleaf:mcp`, lives with the MCP server behind the cargo feature `mcp`
//! (`mcp/stdio.rs`). A generated command contains no code of its own for its action. It builds a
//! JSON input from its arguments, resolves the actor and calls `Dispatcher::dispatch_json` or
//! `ReadRegistry::run_json`. The one addition is `oxleaf:asset:create`, which also takes a local
//! file (`--file`, `--folder`, `--filename`) and stages it as an upload before it dispatches.
//!
//! The module has no public items: its surface is the commands, which `OxleafServiceProvider`
//! registers when the app's registries are built.
//!
//! **Generation**: each registry entry carries a hook that registers the command of its own Rust
//! type, `ActionCommand` or `ReadCommand`, whose clap definition is built at run time from the
//! entry's `META`. The definition has one positional argument that takes every argument raw, so
//! Oxleaf parses the field flags itself and prints its own `--help`.

#![allow(
    clippy::result_large_err,
    reason = "the commands report oxleaf::Error, whose fields are part of the public API"
)]

mod args;
mod asset_file;
mod assets;
mod catalogue;
mod content;
mod deploy;
#[cfg(feature = "testing")]
mod fixture;
mod generated;
mod make;
mod output;
mod schema;
mod stdin;
mod storage;
mod strings;
mod types;
mod user;

use laravel::console::Commands;
use laravel::container::Registrar;
use serde_json::Value;

use crate::action::{ActionRegistry, ReadEntry};

pub(crate) use self::generated::{ActionCommand, ReadCommand};
#[cfg(feature = "testing")]
pub(crate) use self::output::captured as captured_output;
#[cfg(feature = "testing")]
pub(crate) use self::stdin::scripted as scripted_stdin;

/// The hook of a registry entry that registers its generated command.
pub(crate) type Register = fn(&mut Commands);

/// The common flags of every generated command. An input field with one of these names stops the
/// boot.
pub(crate) const COMMON_FLAGS: [&str; 4] = ["as", "input", "json", "help"];

/// The hook of an action entry: registers `oxleaf:<resource>:<verb>` for `A`.
pub(crate) fn action_command<A: crate::action::Action>(commands: &mut Commands) {
    commands.add::<ActionCommand<A>>();
}

/// The hook of a read entry: registers `oxleaf:<resource>:<verb>` for `R`.
pub(crate) fn read_command<R: crate::action::Read>(commands: &mut Commands) {
    commands.add::<ReadCommand<R>>();
}

/// The name of the command of a wire name: `oxleaf:<resource>:<verb>`, the wire name split at its
/// last `_`, with `_` in the resource replaced by `-` (`revision_restore` gives
/// `oxleaf:revision:restore`).
pub(crate) fn command_name(wire_name: &str) -> String {
    match wire_name.rsplit_once('_') {
        Some((resource, verb)) => format!("oxleaf:{}:{verb}", resource.replace('_', "-")),
        None => format!("oxleaf:{wire_name}"),
    }
}

/// What the environment says about the CLI's actor, read once at boot: the value of `OXLEAF_TOKEN`
/// when it is set and not empty. Its `Debug` form never shows the secret.
#[derive(Clone, Default)]
pub(crate) struct CliEnvironment {
    pub(crate) token: Option<String>,
}

impl std::fmt::Debug for CliEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliEnvironment")
            .field("token", &self.token.as_ref().map(|_| ".."))
            .finish()
    }
}

/// Registers the commands of the `register` phase: one generated command per registry entry
/// with `meta.cli` (when both registries built; otherwise the boot stops and runs no command),
/// the catalogue they read their inputs and `--help` from, and the fixed `oxleaf:` commands.
pub(crate) fn register(
    app: &mut Registrar,
    actions: Option<&ActionRegistry>,
    reads: Option<&[ReadEntry]>,
    environment: CliEnvironment,
) {
    app.instance(environment);
    if let (Some(actions), Some(reads)) = (actions, reads) {
        let catalog = generated::Catalog::of(actions, reads);
        for entry in actions.all().iter().filter(|entry| entry.meta.cli) {
            (entry.command())(app.commands());
        }
        for entry in reads.iter().filter(|entry| entry.meta.cli) {
            (entry.command())(app.commands());
        }
        app.instance(catalog);
    }
    let commands = app.commands();
    commands.add::<user::UserCommand>();
    commands.add::<make::MakeContentType>();
    commands.add::<make::MakeBlock>();
    commands.add::<assets::AssetsTransforms>();
    commands.add::<storage::IndexRebuild>();
    commands.add::<storage::StorageStats>();
    commands.add::<strings::StringsCheck>();
    commands.add::<strings::StringsExtract>();
    commands.add::<content::ContentMigrate>();
    commands.add::<deploy::Deploy>();
    commands.add::<schema::SchemaDiffCommand>();
    commands.add::<schema::SchemaSnapshotCommand>();
    commands.add::<types::TypesCommand>();
    commands.add::<catalogue::CatalogueCommand>();
}

/// The fixture commands, which test mode's one entry point registers
/// (`crate::testing::mode::register`).
#[cfg(feature = "testing")]
pub(crate) fn register_fixture_commands(commands: &mut Commands) {
    fixture::register(commands);
}

/// The boot check of the generated commands: the first input field of an entry with `meta.cli` that
/// is named like a common flag, as `input field collides with a common flag: <wire_name>.<field>`.
pub(crate) fn flag_collision(actions: &ActionRegistry, reads: &[ReadEntry]) -> Option<String> {
    let entries = actions
        .all()
        .iter()
        .filter(|entry| entry.meta.cli)
        .map(|entry| (entry.meta.wire_name, &entry.input_schema))
        .chain(
            reads
                .iter()
                .filter(|entry| entry.meta.cli)
                .map(|entry| (entry.meta.name, &entry.input_schema)),
        );
    for (wire_name, schema) in entries {
        if let Some(Value::Object(properties)) = schema.get("properties")
            && let Some(field) = properties
                .keys()
                .find(|field| COMMON_FLAGS.contains(&field.as_str()))
        {
            return Some(format!(
                "input field collides with a common flag: {wire_name}.{field}"
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_the_wire_name_split_at_its_last_underscore() {
        let cases = [
            ("leaf_update", "oxleaf:leaf:update"),
            ("revision_restore", "oxleaf:revision:restore"),
            ("user_invite", "oxleaf:user:invite"),
            ("invitation_resend", "oxleaf:invitation:resend"),
            ("schema_describe", "oxleaf:schema:describe"),
            ("move_preview", "oxleaf:move:preview"),
            ("leaf_delete_check", "oxleaf:leaf-delete:check"),
            ("note_touch", "oxleaf:note:touch"),
            ("extension_list", "oxleaf:extension:list"),
            ("kit_stamp_create", "oxleaf:kit-stamp:create"),
        ];
        for (wire_name, command) in cases {
            assert_eq!(command_name(wire_name), command, "{wire_name}");
        }
    }
}

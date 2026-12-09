//! `oxleaf:catalogue`: every action, read and `oxleaf:` command of the app as one JSON object, so
//! reference documentation, a site's agent or a tool can read them without running them.
//!
//! It needs no actor and changes nothing: it reads the two registries and the console's command
//! list of the booted app, and lists every entry whatever the caller may use.

use std::collections::BTreeMap;

use laravel::console::{Command, Console, clap};
use serde_json::{Value, json};

use super::command_name;
use super::output::Output;
use crate::action::{ActionEntry, ActionRegistry, Permission, ReadEntry, ReadRegistry};

/// Print every action, read and oxleaf: command as one JSON object; changes nothing.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:catalogue")]
pub(crate) struct CatalogueCommand {}

impl Command for CatalogueCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let actions = laravel::resolve::<ActionRegistry>().await?;
        let reads = laravel::resolve::<ReadRegistry>().await?;
        let catalogue = catalogue(actions.all(), reads.all(), &listed_commands());
        Output::new(false).success(console, &catalogue);
        Ok(0)
    }
}

/// The catalogue of these entries and commands: `oxleaf` (the crate's version), `actions`, `reads`
/// and `commands`.
fn catalogue(actions: &[ActionEntry], reads: &[ReadEntry], commands: &[(String, String)]) -> Value {
    // The entry each generated command came from, by command name.
    let generated: BTreeMap<String, &str> = actions
        .iter()
        .filter(|entry| entry.meta.cli)
        .map(|entry| entry.meta.wire_name)
        .chain(
            reads
                .iter()
                .filter(|entry| entry.meta.cli)
                .map(|entry| entry.meta.name),
        )
        .map(|wire_name| (command_name(wire_name), wire_name))
        .collect();
    let mut commands: Vec<&(String, String)> = commands
        .iter()
        .filter(|(name, _)| name.starts_with("oxleaf:"))
        .collect();
    commands.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));

    json!({
        "oxleaf": env!("CARGO_PKG_VERSION"),
        "actions": actions.iter().map(action).collect::<Vec<Value>>(),
        "reads": reads.iter().map(read).collect::<Vec<Value>>(),
        "commands": commands
            .into_iter()
            .map(|(name, description)| json!({
                "name": name,
                "description": description,
                "entry": generated.get(name),
            }))
            .collect::<Vec<Value>>(),
    })
}

fn action(entry: &ActionEntry) -> Value {
    let meta = &entry.meta;
    json!({
        "wire_name": meta.wire_name,
        "name": meta.name,
        "namespace": entry.namespace,
        "title": meta.title,
        "description": meta.description,
        "needs": needs(meta.needs),
        "user_only": meta.user_only,
        "destructive": meta.destructive,
        "command": meta.cli.then(|| command_name(meta.wire_name)),
        "mcp_tool": meta.mcp.then_some(meta.wire_name),
        "input_schema": entry.input_schema,
        "output_schema": entry.output_schema,
    })
}

fn read(entry: &ReadEntry) -> Value {
    let meta = &entry.meta;
    json!({
        "wire_name": meta.name,
        "struct_name": meta.struct_name,
        "namespace": entry.namespace,
        "title": meta.title,
        "description": meta.description,
        "needs": needs(meta.needs),
        "user_only": meta.user_only,
        "command": meta.cli.then(|| command_name(meta.name)),
        "mcp_tool": meta.mcp.then_some(meta.name),
        "input_schema": entry.input_schema,
        "output_schema": entry.output_schema,
    })
}

/// The permissions of `META.needs` in their order, as strings: `leaf.edit`, a capability's wire
/// form, `self_service`.
fn needs(permissions: &[Permission]) -> Vec<String> {
    permissions
        .iter()
        .map(|permission| match permission {
            Permission::Leaf(action) => format!("leaf.{}", action.as_str()),
            Permission::Capability(capability) => capability.as_str().to_owned(),
            Permission::SelfService => "self_service".to_owned(),
        })
        .collect()
}

/// Every command of the app's console with the text its `--help` prints first: the summary of
/// its definition.
fn listed_commands() -> Vec<(String, String)> {
    laravel::console::commands()
        .get_subcommands()
        .map(|command| {
            let summary = command
                .get_about()
                .or_else(|| command.get_long_about())
                .map(ToString::to_string)
                .unwrap_or_default();
            (command.get_name().to_owned(), summary)
        })
        .collect()
}

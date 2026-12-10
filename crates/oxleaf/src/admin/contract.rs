//! `oxleaf:admin:contract`: the admin's generated contract files. With the cargo feature `testing`
//! only.
//!
//! ```text
//! <app> oxleaf:admin:contract --out <dir> [--snapshots] [--vectors <inputs.json>]
//! ```
//!
//! It writes `<dir>/contract.gen.json` (the actions and reads with their JSON Schemas, the screens,
//! the enumerations and the message keys); with `--snapshots`, on the `ux` seed, also
//! `ux-schema.gen.json` (`schema_describe` as `ada`) and `ux-documents.gen.json` (`leaf_get` as
//! `ada` for ten leaves); with `--vectors` also `vectors.gen.json`, the expected results of the
//! validation, rich text and slug vectors, computed here. Every file has sorted keys, two-space
//! indentation and one trailing newline. Exit code 1 when `<dir>` is not writable or the inputs do
//! not parse.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use laravel::console::{Command, Console, clap};
use serde_json::{Map, Value, json};

use crate::action::{ActionRegistry, Principal, ReadRegistry, Runtime};
use crate::id::UserId;

/// The leaves whose documents `ux-documents.gen.json` holds, as `<leaf>@<site>`.
const DOCUMENTS: [(&str, &str); 10] = [
    ("leaf.home", "demo-en"),
    ("leaf.about", "demo-en"),
    ("leaf.services", "demo-en"),
    ("leaf.helloOxleaf", "demo-en"),
    ("leaf.releaseNotes", "demo-en"),
    ("leaf.longPage", "demo-en"),
    ("leaf.mainMenu", "demo-en"),
    ("leaf.settings", "demo-en"),
    ("leaf.about", "demo-nl"),
    ("leaf.helloOxleaf", "demo-nl"),
];

/// Write the admin's generated contract files.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:admin:contract")]
pub(crate) struct ContractCommand {
    /// The directory to write into.
    #[arg(long)]
    out: PathBuf,
    /// Also write the snapshots of the `ux` seed: its schema description and ten documents.
    #[arg(long)]
    snapshots: bool,
    /// Also write the vectors computed from this inputs file.
    #[arg(long)]
    vectors: Option<PathBuf>,
}

impl Command for ContractCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let inputs = match &self.vectors {
            Some(path) => match std::fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            {
                Some(inputs) => Some(inputs),
                None => {
                    console.error(format!("cannot read the inputs {}", path.display()));
                    return Ok(1);
                }
            },
            None => None,
        };
        let mut files: Vec<(&str, Value)> = vec![("contract.gen.json", contract().await?)];
        if self.snapshots {
            files.push(("ux-schema.gen.json", schema_snapshot().await?));
            files.push(("ux-documents.gen.json", documents().await?));
        }
        if let Some(inputs) = &inputs {
            files.push(("vectors.gen.json", vectors(inputs).await?));
        }
        for (name, value) in files {
            if let Err(error) = write(&self.out, name, &value) {
                console.error(format!(
                    "cannot write {}: {error}",
                    self.out.join(name).display()
                ));
                return Ok(1);
            }
        }
        Ok(0)
    }
}

/// Writes a value as sorted, indented JSON with one trailing newline.
fn write(dir: &Path, name: &str, value: &Value) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(&sorted(value)).map_err(std::io::Error::other)?;
    text.push('\n');
    std::fs::write(dir.join(name), text)
}

/// The value with the keys of every object sorted.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                out.insert(key.clone(), sorted(&object[key]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

async fn service<T: ?Sized + Send + Sync + 'static>() -> laravel::Result<Arc<T>> {
    Ok(laravel::resolve::<T>().await?.into())
}

/// `ada` of the `ux` seed, acting through the admin.
fn ada() -> Principal {
    Principal::admin(
        UserId::from_uuid(crate::testing::fixture_id("user.ada"))
            .expect("a fixture id is never nil"),
    )
}

/// `contract.gen.json`.
async fn contract() -> laravel::Result<Value> {
    let actions = service::<ActionRegistry>().await?;
    let reads = service::<ReadRegistry>().await?;
    let mut action_map = Map::new();
    for entry in actions.all() {
        action_map.insert(
            entry.meta.wire_name.to_owned(),
            json!({
                "struct": entry.meta.name,
                "input": entry.input_schema,
                "output": entry.output_schema,
            }),
        );
    }
    let mut read_map = Map::new();
    for entry in reads.all() {
        read_map.insert(
            entry.meta.name.to_owned(),
            json!({ "input": entry.input_schema, "output": entry.output_schema }),
        );
    }
    read_map.insert(
        super::refs::NAME.to_owned(),
        json!({
            "input": schema_of::<super::refs::RefSummaries>(),
            "output": schema_of::<super::refs::RefSummariesOutput>(),
        }),
    );
    let mut message_keys: Vec<&str> = crate::schema::MESSAGE_KEYS
        .iter()
        .chain(super::SERVER_MESSAGE_KEYS.iter())
        .copied()
        .collect();
    message_keys.sort_unstable();
    message_keys.dedup();
    Ok(json!({
        "actions": action_map,
        "reads": read_map,
        "screens": super::screens::contract_screens(),
        "enums": enums(),
        "message_keys": message_keys,
    }))
}

/// The JSON Schema of a type.
fn schema_of<T: schemars::JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

/// The enumerations of the admin's contract, by name.
fn enums() -> Value {
    use crate::action::ErrorKind;
    use crate::auth::{Capability, LeafAction};
    let error_kinds: Vec<&str> = [
        ErrorKind::InvalidInput,
        ErrorKind::Unauthenticated,
        ErrorKind::PermissionDenied,
        ErrorKind::NotFound,
        ErrorKind::StaleVersion,
        ErrorKind::InUse,
        ErrorKind::Conflict,
        ErrorKind::Trashed,
        ErrorKind::ValidationFailed,
        ErrorKind::NotAllowedHere,
        ErrorKind::RateLimited,
        ErrorKind::Unavailable,
        ErrorKind::Internal,
    ]
    .iter()
    .map(ErrorKind::wire)
    .collect();
    let leaf_actions: Vec<Value> = LeafAction::ALL.iter().map(|action| json!(action)).collect();
    let capabilities: Vec<Value> = Capability::ALL
        .iter()
        .map(|capability| json!(capability))
        .collect();
    let audit_codes: Vec<String> = crate::audit::AuditCode::ALL
        .iter()
        .map(|code| code.as_str().to_owned())
        .collect();
    json!({
        "status": ["draft", "published", "changed", "scheduled", "disabled"],
        "revision_event": ["created", "updated", "published", "unpublished", "scheduled", "restored", "copied"],
        "validation_tier": ["save", "publish"],
        "panel_kind": ["list", "tree", "single"],
        "field_type": ["text", "rich-text", "number", "boolean", "date-time", "email", "select", "multi-select", "relation", "asset", "link", "blocks", "struct", "list"],
        "link_type": ["page", "url", "email", "phone"],
        "user_status": ["invited", "active", "deactivated"],
        "redirect_origin": ["automatic", "manual"],
        "redirect_type": ["301", "302"],
        "trash_kind": ["leaf", "asset"],
        "asset_type": ["image", "document", "video", "other"],
        "preview_mode": ["client-merge", "autosave-reload"],
        "admin_language": ["en", "nl"],
        "theme": ["system", "light", "dark"],
        "error_kind": error_kinds,
        "leaf_action": leaf_actions,
        "capability": capabilities,
        "source": ["admin", "cli", "mcp", "scheduler", "extension"],
        "actor_kind": ["user", "token", "system", "extension"],
        "audit_code": audit_codes,
    })
}

/// `schema_describe` as `ada`.
async fn schema_snapshot() -> laravel::Result<Value> {
    let reads = service::<ReadRegistry>().await?;
    reads
        .run_json(&ada(), "schema_describe", json!({}))
        .await
        .map_err(|error| laravel::Error::msg(format!("oxleaf: schema_describe failed: {error}")))
}

/// `leaf_get` as `ada` for each document of [`DOCUMENTS`], by `<leaf>@<site>`.
async fn documents() -> laravel::Result<Value> {
    let mut out = Map::new();
    for (leaf, site) in DOCUMENTS {
        out.insert(format!("{leaf}@{site}"), document(leaf, site).await?);
    }
    Ok(Value::Object(out))
}

async fn document(leaf: &str, site: &str) -> laravel::Result<Value> {
    let reads = service::<ReadRegistry>().await?;
    let id = crate::testing::fixture_id(leaf).to_string();
    reads
        .run_json(&ada(), "leaf_get", json!({ "leaf": id, "site": site }))
        .await
        .map_err(|error| {
            laravel::Error::msg(format!("oxleaf: leaf_get {leaf}@{site} failed: {error}"))
        })
}

/// `vectors.gen.json`.
async fn vectors(inputs: &Value) -> laravel::Result<Value> {
    let mut validation = Vec::new();
    for vector in inputs["validation"].as_array().into_iter().flatten() {
        validation.push(validation_vector(vector).await?);
    }
    let runtime = service::<Runtime>().await?;
    let mark_order = runtime.schema.rich_text().mark_order.clone();
    let richtext: Vec<Value> = inputs["richtext"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|vector| {
            json!({
                "id": vector["id"],
                "input": vector["input"],
                "canonical": crate::schema::document::canonical::canonical(&vector["input"], &mark_order),
            })
        })
        .collect();
    let slugs: Vec<Value> = inputs["slugs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|input| json!({ "input": input, "expected": crate::site::tree::slugify(input) }))
        .collect();
    Ok(json!({ "validation": validation, "richtext": richtext, "slugs": slugs }))
}

/// One validation vector: the document snapshot with the patch applied, and the problems the
/// validator reports for it taken as the input of a write, both tiers (what the admin checks in
/// the browser before it sends the document).
async fn validation_vector(vector: &Value) -> laravel::Result<Value> {
    let name = vector["document"].as_str().unwrap_or_default();
    let (leaf, site) = name.split_once('@').unwrap_or((name, ""));
    let doc = document(leaf, site).await?;
    let mut fields = doc["fields"].clone();
    for patch in vector["patch"].as_array().into_iter().flatten() {
        apply_patch(&mut fields, patch);
    }
    let content_type = doc["content_type"].as_str().unwrap_or_default().to_owned();
    let runtime = service::<Runtime>().await?;
    let stored: crate::storage::Fields = serde_json::from_value(fields.clone()).unwrap_or_default();
    let expected = match runtime.schema.references(&content_type, &stored) {
        Ok(references) => {
            let known =
                crate::editorial::KnownTargets::load(runtime.storage.as_ref(), site, &references)
                    .await
                    .map_err(|error| laravel::Error::msg(error.to_string()))?
                    .with_assets(&runtime.reader.exec(), &references)
                    .await
                    .map_err(|error| laravel::Error::msg(error.to_string()))?;
            runtime
                .schema
                .input_problems(&content_type, &stored, &known)
                .unwrap_or_default()
        }
        Err(_) => Vec::new(),
    };
    let expected: Vec<Value> = expected
        .iter()
        .map(|problem| {
            json!({
                "path": problem.path.as_str(),
                "key": problem.key,
                "args": problem.args,
                "tier": problem.tier,
            })
        })
        .collect();
    Ok(json!({
        "id": vector["id"],
        "content_type": content_type,
        "slug": doc["slug"],
        "fields": fields,
        "expected": expected,
    }))
}

/// Applies one patch operation: `set` the value at a path, or `remove_at` an index of the array at
/// a path. `{ "repeat": s, "times": n }` stands for `s` repeated `n` times; `{ "uid": name }` in a
/// path names the block or item whose `_uid` is that fixture name's identifier.
fn apply_patch(fields: &mut Value, patch: &Value) {
    let path = patch["path"].as_array().cloned().unwrap_or_default();
    let Some(target) = walk(fields, &path) else {
        return;
    };
    match patch["op"].as_str() {
        Some("set") => {
            let value = &patch["value"];
            *target = match (
                value.get("repeat").and_then(Value::as_str),
                value.get("times").and_then(Value::as_u64),
            ) {
                (Some(text), Some(times)) => {
                    Value::String(text.repeat(usize::try_from(times).unwrap_or(0)))
                }
                _ => value.clone(),
            };
        }
        Some("remove_at") => {
            if let (Some(items), Some(index)) = (target.as_array_mut(), patch["index"].as_u64())
                && let Ok(index) = usize::try_from(index)
                && index < items.len()
            {
                items.remove(index);
            }
        }
        _ => {}
    }
}

/// The value at a path, created as `null` when a field of an object is missing.
fn walk<'a>(mut value: &'a mut Value, path: &[Value]) -> Option<&'a mut Value> {
    for segment in path {
        if let Some(field) = segment.get("field").and_then(Value::as_str) {
            let object = value.as_object_mut()?;
            value = object.entry(field.to_owned()).or_insert(Value::Null);
        } else {
            let uid = segment.get("uid").and_then(Value::as_str)?;
            let id = crate::testing::fixture_id(uid).to_string();
            value = value
                .as_array_mut()?
                .iter_mut()
                .find(|item| item.get("_uid").and_then(Value::as_str) == Some(id.as_str()))?;
        }
    }
    Some(value)
}

//! The resource descriptions an app booted with: Oxleaf's six core resources, then every
//! extension's resources in registration order. They are checked once at boot against the
//! registries, written once in their canonical form (which the admin version hashes), and
//! described to each principal by the admin-only read `resource_describe`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::navigation::Navigation;
use super::resource::LeafSlot;
use super::resource::{
    ActionFacts, Control, ControlKind, Cx, FieldKind, Form, FormField, Options, Ref, Resource,
    Section, Table, permission_wire,
};
use crate::action::{ActionEntry, Error, ExtensionInfo, Extensions, Principal, ReadEntry, Runtime};
use crate::audit::TargetKind;
use crate::auth::AccessSummary;
use crate::schema::{FieldType, Label};

/// The name of the admin-only read that describes the resources.
pub(crate) const DESCRIBE: &str = "resource_describe";

/// The name of the admin-only read that lists the actors of the audit log.
pub(crate) const AUDIT_ACTORS: &str = "audit_actor_list";

/// The input of `resource_describe`: no fields.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceDescribe {}

/// The output of `resource_describe`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct ResourceDescribeOutput {
    /// Every resource the principal may see: the core resources, then the extensions'.
    pub(crate) resources: Vec<Value>,
    /// Every registered extension, in registration order.
    pub(crate) extensions: Vec<Value>,
    /// The sidebar groups of the extensions.
    pub(crate) nav: Vec<Value>,
    /// The leaf slots of the resources the principal may see.
    pub(crate) slots: Vec<Value>,
    /// The labels of every registered extension key.
    pub(crate) labels: DescribedLabels,
}

/// The labels of `resource_describe`, by key.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct DescribedLabels {
    /// Extension capabilities.
    pub(crate) capabilities: BTreeMap<String, Value>,
    /// Extension audit codes.
    pub(crate) audit_codes: BTreeMap<String, Value>,
    /// Extension audit target kinds.
    pub(crate) target_kinds: BTreeMap<String, Value>,
    /// Extension message keys.
    pub(crate) messages: BTreeMap<String, Value>,
}

/// The input of `audit_actor_list`: no fields.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AuditActorList {}

/// The output of `audit_actor_list`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct AuditActorItems {
    /// The users by name, then each user's tokens.
    pub(crate) items: Vec<AuditActor>,
}

/// One actor of `audit_actor_list`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct AuditActor {
    /// The user's or the token's identifier.
    pub(crate) value: String,
    /// The user's name, or "{token} ({owner})".
    pub(crate) label: String,
    /// `user` or `token`.
    pub(crate) kind: String,
}

/// The input and output schemas of the admin-only reads, by name.
pub(crate) fn admin_read_schemas() -> Vec<(&'static str, Value, Value)> {
    let schema = |value: schemars::Schema| serde_json::to_value(value).unwrap_or(Value::Null);
    vec![
        (
            super::refs::NAME,
            schema(schemars::schema_for!(super::refs::RefSummaries)),
            crate::action::output_schema::<super::refs::RefSummariesOutput>(),
        ),
        (
            DESCRIBE,
            schema(schemars::schema_for!(ResourceDescribe)),
            crate::action::output_schema::<ResourceDescribeOutput>(),
        ),
        (
            AUDIT_ACTORS,
            schema(schemars::schema_for!(AuditActorList)),
            crate::action::output_schema::<AuditActorItems>(),
        ),
    ]
}

/// One described resource: its namespace (`None` for a core resource) and the description.
#[derive(Debug)]
pub(crate) struct Described {
    pub(crate) namespace: Option<&'static str>,
    pub(crate) resource: Resource,
}

impl Described {
    /// The handle.
    pub(crate) fn handle(&self) -> String {
        self.resource.handle(self.namespace)
    }
}

/// The checked descriptions, an instance of the app's container.
#[derive(Debug)]
pub(crate) struct Descriptions {
    items: Vec<Described>,
    /// Control metadata indexed by the action's wire name.
    facts: BTreeMap<String, ActionFacts>,
    /// The canonical JSON of every description, which the admin version hashes.
    canonical: String,
    /// The site's order of the extension groups and the hidden ones.
    navigation: Navigation,
    /// The audit codes of the extensions, in registration order: options of an audit code filter
    /// after the core codes.
    audit_codes: Vec<Value>,
}

impl Descriptions {
    /// The core descriptions and the extensions' resources, checked against the registries: the
    /// first problem, as the boot error's text after `oxleaf: `.
    ///
    /// # Errors
    ///
    /// An unknown read or action, a member or input the registries do not know, a text without
    /// Dutch, and the other problems of a description.
    pub(crate) fn build(
        extensions: &Extensions,
        actions: &[ActionEntry],
        reads: &[ReadEntry],
        navigation: &Navigation,
        content_type: &dyn Fn(&str) -> bool,
        mail: &laravel::config::mail::Mail,
    ) -> Result<Descriptions, String> {
        if let Some(namespace) = navigation.unknown(|namespace| {
            extensions
                .iter()
                .any(|extension| extension.namespace == namespace)
        }) {
            return Err(format!("unknown namespace in navigation: {namespace}"));
        }
        for extension in extensions.iter() {
            let labels = std::iter::once(&extension.label)
                .chain(extension.capabilities.iter().map(|(_, label)| label))
                .chain(extension.audit_codes.iter().map(|(_, label)| label))
                .chain(extension.target_kinds.iter().map(|(_, label)| label))
                .chain(extension.messages.iter().map(|(_, label)| label));
            for label in labels {
                if !label.languages().any(|(language, _)| language == "nl") {
                    return Err(format!(
                        "extension {}: missing nl text \"{}\"",
                        extension.namespace,
                        label.en()
                    ));
                }
            }
        }
        let mut items: Vec<Described> = super::resources::core(mail)
            .into_iter()
            .map(|resource| Described {
                namespace: None,
                resource,
            })
            .collect();
        for extension in extensions.iter() {
            items.extend(extension.resources.iter().map(|resource| Described {
                namespace: Some(extension.namespace),
                resource: resource.clone(),
            }));
        }
        let admin_reads = admin_read_schemas();
        let known = Known {
            actions,
            reads,
            admin_reads: &admin_reads,
            extensions,
        };
        for (index, described) in items.iter().enumerate() {
            let handle = described.handle();
            let fail = |problem: String| format!("resource {handle}: {problem}");
            if items[..index]
                .iter()
                .any(|earlier| earlier.handle() == handle)
            {
                return Err(fail("duplicate resource".to_owned()));
            }
            check(described, &known).map_err(fail)?;
        }
        for extension in extensions.iter() {
            for slot in &extension.slots {
                let handle = slot.handle(extension.namespace);
                slot_ok(slot, extension, &known, content_type)
                    .map_err(|problem| format!("leaf slot {handle}: {problem}"))?;
            }
        }
        // A filter's query value takes the type of its read's input, in the loader and in the
        // browser's own reads of a leaf slot or a related table (admin-resources.md 5.3, 11.3).
        for described in &mut items {
            for table in described.resource.tables_mut() {
                let input = known.read(table.read).map(|read| read.input);
                for filter in &mut table.filters {
                    filter.value = super::resource_loader::value_type(input, filter.input_key());
                }
            }
        }
        let facts: BTreeMap<String, ActionFacts> = actions
            .iter()
            .map(|entry| {
                (
                    entry.meta.wire_name.to_owned(),
                    ActionFacts {
                        needs: entry.meta.needs.iter().map(permission_wire).collect(),
                        user_only: entry.meta.user_only,
                        destructive: entry.meta.destructive,
                    },
                )
            })
            .collect();
        let mut descriptions = Descriptions {
            items,
            facts,
            canonical: String::new(),
            navigation: navigation.clone(),
            audit_codes: extensions
                .iter()
                .flat_map(|extension| extension.audit_codes.iter().map(|(code, _)| json!(code)))
                .collect(),
        };
        let canonical: Vec<Value> = descriptions
            .items
            .iter()
            .map(|described| descriptions.json(described, None))
            .collect();
        descriptions.canonical = Value::Array(canonical).to_string();
        Ok(descriptions)
    }

    /// The canonical JSON of every description, before filtering and before its texts are resolved.
    pub(crate) fn canonical(&self) -> &str {
        &self.canonical
    }

    /// Every description, core first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Described> {
        self.items.iter()
    }

    /// The description with this handle.
    pub(crate) fn find(&self, handle: &str) -> Option<&Described> {
        self.items
            .iter()
            .find(|described| described.handle() == handle)
    }

    /// A description as JSON, with its texts in `language` (`None`: unresolved).
    pub(crate) fn json(&self, described: &Described, language: Option<&str>) -> Value {
        let facts = |action: &str| self.facts.get(action).cloned();
        let enums = |family: &str| {
            let mut values = enum_values(family);
            if family == "audit.action" {
                values.extend(self.audit_codes.iter().cloned());
            }
            values
        };
        let cx = Cx {
            language,
            action: &facts,
            enums: &enums,
        };
        described.resource.json(described.namespace, &cx)
    }

    /// The output of `resource_describe` for a principal whose admin language is `language`.
    pub(crate) fn describe(
        &self,
        extensions: &Extensions,
        summary: &AccessSummary,
        language: &str,
    ) -> Value {
        let text = |label: &Label| json!({ "text": label.get(language) });
        let visible: Vec<&Described> = self
            .items
            .iter()
            .filter(|described| may_see(&described.resource, summary))
            .collect();
        let resources: Vec<Value> = visible
            .iter()
            .map(|described| self.json(described, Some(language)))
            .collect();
        let mut groups: Vec<(&str, Value)> = Vec::new();
        let mut slots = Vec::new();
        let mut labels = DescribedLabels {
            capabilities: BTreeMap::new(),
            audit_codes: BTreeMap::new(),
            target_kinds: BTreeMap::new(),
            messages: BTreeMap::new(),
        };
        let mut listed = Vec::new();
        for extension in extensions.iter() {
            listed
                .push(json!({ "namespace": extension.namespace, "label": text(&extension.label) }));
            let items: Vec<Value> = visible
                .iter()
                .filter(|described| {
                    described.namespace == Some(extension.namespace) && described.resource.nav
                })
                .map(|described| {
                    let resolved = Cx {
                        language: Some(language),
                        action: &|_| None,
                        enums: &enum_values,
                    };
                    let [path, _, _] = described.resource.paths(described.namespace);
                    json!({
                        "resource": described.handle(),
                        "label": described.resource.label.json(&resolved),
                        "path": path,
                    })
                })
                .collect();
            if !items.is_empty() {
                groups.push((
                    extension.namespace,
                    json!({
                        "namespace": extension.namespace,
                        "heading": text(&extension.label),
                        "items": items,
                    }),
                ));
            }
            let resolved = Cx {
                language: Some(language),
                action: &|_| None,
                enums: &enum_values,
            };
            for slot in &extension.slots {
                let shown = slot.resource_name().is_some_and(|name| {
                    visible.iter().any(|described| {
                        described.namespace == Some(extension.namespace)
                            && described.resource.name() == name
                    })
                });
                if shown {
                    slots.push(slot.json(extension.namespace, &resolved));
                }
            }
            for (capability, label) in &extension.capabilities {
                labels
                    .capabilities
                    .insert(capability.key().to_owned(), text(label));
            }
            for (code, label) in &extension.audit_codes {
                labels.audit_codes.insert((*code).to_owned(), text(label));
            }
            for (kind, label) in &extension.target_kinds {
                labels
                    .target_kinds
                    .insert(kind.as_str().to_owned(), text(label));
            }
            for (key, label) in &extension.messages {
                labels.messages.insert((*key).to_owned(), text(label));
            }
        }
        serde_json::to_value(ResourceDescribeOutput {
            resources,
            extensions: listed,
            nav: self.navigation.arrange(groups),
            slots,
            labels,
        })
        .unwrap_or(Value::Null)
    }
}

/// Runs `resource_describe` as the principal.
///
/// # Errors
///
/// `Internal` when the descriptions are not registered; the storage errors of the read.
pub(crate) async fn run_describe(
    runtime: &Runtime,
    principal: &Principal,
    user: crate::id::UserId,
) -> Result<Value, Error> {
    let descriptions = laravel::resolve::<Descriptions>()
        .await
        .map_err(|_| Error::internal())?;
    let language = crate::auth::admin_language_of(runtime, user).await?;
    let summary = runtime.access.summary(principal).await;
    Ok(descriptions.describe(&runtime.extensions, &summary, language))
}

/// Runs `audit_actor_list` as the principal.
///
/// # Errors
///
/// `PermissionDenied` without `audit.view`; the storage errors of the read.
pub(crate) async fn run_audit_actors(
    runtime: &Runtime,
    principal: &Principal,
) -> Result<Value, Error> {
    let items = crate::auth::audit_actors(runtime, principal).await?;
    Ok(json!({ "items": items }))
}

/// Whether the principal holds at least one permission of the resource's `needs`.
pub(crate) fn may_see(resource: &Resource, summary: &AccessSummary) -> bool {
    resource.needs.iter().any(|need| holds(need, summary, None))
}

/// Whether the principal holds a permission: a leaf action or scoped capability on `site`, or on
/// any site without one; an install-wide capability; `self`, which every user holds.
pub(crate) fn holds(
    permission: &crate::action::Permission,
    summary: &AccessSummary,
    site: Option<&str>,
) -> bool {
    use crate::action::Permission;
    let sites = summary
        .sites
        .iter()
        .filter(|access| site.is_none_or(|site| access.site == site));
    match permission {
        Permission::SelfService => true,
        Permission::Leaf(action) => sites
            .into_iter()
            .any(|access| access.leaf_actions.contains(action)),
        Permission::Capability(capability) => {
            summary.capabilities.contains(capability)
                || sites
                    .into_iter()
                    .any(|access| access.capabilities.contains(capability))
        }
    }
}

/// The enumerations of the admin's contract, by name, each from its Rust type: from the type's JSON
/// Schema where it has one, which lists every variant by construction, else from the type's `ALL`
/// constant, which its `from_wire` reads with. A new variant so reaches the contract, and the gate
/// `generated` fails until the client's generated files follow.
pub(crate) fn enums() -> Value {
    use crate::action::{ErrorKind, Source};
    use crate::audit::ActorKind;
    use crate::auth::{AdminLanguage, Capability, LeafAction, Theme, UserStatus};
    use crate::delivery::redirects::RedirectOrigin;
    use crate::delivery::{PreviewMode, RedirectStatus};
    use crate::editorial::{RevisionEvent, Status, TrashKind};
    use crate::schema::{AssetKind, FieldType, LinkType, PanelKind, Tier};
    let error_kinds: Vec<&str> = ErrorKind::ALL.iter().map(ErrorKind::wire).collect();
    let leaf_actions: Vec<Value> = LeafAction::ALL.iter().map(|action| json!(action)).collect();
    let capabilities: Vec<Value> = Capability::ALL
        .iter()
        .map(|capability| json!(capability))
        .collect();
    let audit_codes: Vec<String> = crate::audit::AuditCode::ALL
        .iter()
        .map(|code| code.as_str().to_owned())
        .collect();
    // The redirect type is the number 301 or 302 on the wire; the contract lists it as text.
    let redirect_types: Vec<String> = wire_forms::<RedirectStatus>()
        .iter()
        .map(Value::to_string)
        .collect();
    json!({
        "status": wire_forms::<Status>(),
        "revision_event": wire_forms::<RevisionEvent>(),
        "validation_tier": wire_forms::<Tier>(),
        "panel_kind": PanelKind::ALL.map(PanelKind::wire),
        "field_type": FieldType::ALL.map(FieldType::wire),
        "link_type": LinkType::ALL.map(LinkType::wire),
        "user_status": wire_forms::<UserStatus>(),
        "redirect_origin": wire_forms::<RedirectOrigin>(),
        "redirect_type": redirect_types,
        "trash_kind": wire_forms::<TrashKind>(),
        "asset_type": wire_forms::<AssetKind>(),
        "preview_mode": wire_forms::<PreviewMode>(),
        "admin_language": wire_forms::<AdminLanguage>(),
        "theme": wire_forms::<Theme>(),
        "error_kind": error_kinds,
        "leaf_action": leaf_actions,
        "capability": capabilities,
        "source": wire_forms::<Source>(),
        "actor_kind": wire_forms::<ActorKind>(),
        "audit_code": audit_codes,
    })
}

/// The values of an enumeration's JSON Schema, in declaration order: its `enum` list, or the
/// `const` or `enum` of each member of its `oneOf` or `anyOf` (schemars writes one member per
/// variant with a doc comment).
pub(crate) fn wire_forms<T: schemars::JsonSchema>() -> Vec<Value> {
    fn collect(schema: &Value, forms: &mut Vec<Value>) {
        if let Some(values) = schema.get("enum").and_then(Value::as_array) {
            forms.extend(values.iter().cloned());
        }
        if let Some(value) = schema.get("const") {
            forms.push(value.clone());
        }
        for key in ["oneOf", "anyOf"] {
            for member in schema
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                collect(member, forms);
            }
        }
    }
    let mut forms = Vec::new();
    collect(
        &serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null),
        &mut forms,
    );
    forms
}

/// The core audit codes in the order the audit log's "Action" filter lists them.
const AUDIT_ACTION_ORDER: [&str; 30] = [
    "created",
    "updated",
    "published",
    "unpublished",
    "scheduled_publish",
    "cancelled_schedule",
    "trashed",
    "restored_from_trash",
    "purged",
    "trash_emptied",
    "moved",
    "reordered",
    "enabled_on_site",
    "disabled_on_site",
    "translated",
    "restored",
    "asset_uploaded",
    "asset_updated",
    "asset_moved",
    "folder_created",
    "folder_deleted",
    "redirect_created",
    "redirect_updated",
    "redirect_deleted",
    "token_created",
    "token_revoked",
    "user_invited",
    "user_updated",
    "user_deactivated",
    "user_reactivated",
];

/// The wire values of an enumeration family the descriptions name (`language`, `redirect.type`,
/// `audit.action`, …), in declaration order, the audit codes in the order of the audit log's
/// filter; empty for an unknown family.
pub(crate) fn enum_values(family: &str) -> Vec<Value> {
    if family == "audit.action" {
        return AUDIT_ACTION_ORDER.iter().map(|code| json!(code)).collect();
    }
    let name = match family {
        "language" => "admin_language",
        "redirect.type" => "redirect_type",
        "redirect.origin" => "redirect_origin",
        "userStatus" => "user_status",
        "trash.kind" => "trash_kind",
        "asset.type" => "asset_type",
        "leafAction" => "leaf_action",
        "audit.action" => "audit_code",
        "revision.event" => "revision_event",
        "panel.kind" => "panel_kind",
        "error.kind" => "error_kind",
        other => other,
    };
    enums()
        .get(name)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

// --- the boot checks ---

struct Known<'a> {
    actions: &'a [ActionEntry],
    reads: &'a [ReadEntry],
    admin_reads: &'a [(&'static str, Value, Value)],
    extensions: &'a Extensions,
}

/// A read's schemas and its namespace.
struct ReadFacts<'a> {
    input: &'a Value,
    output: &'a Value,
    namespace: Option<&'static str>,
}

impl Known<'_> {
    fn read(&self, name: &str) -> Option<ReadFacts<'_>> {
        if let Some(entry) = self.reads.iter().find(|entry| entry.meta.name == name) {
            return Some(ReadFacts {
                input: &entry.input_schema,
                output: &entry.output_schema,
                namespace: entry.namespace,
            });
        }
        self.admin_reads
            .iter()
            .find(|(admin, _, _)| *admin == name)
            .map(|(_, input, output)| ReadFacts {
                input,
                output,
                namespace: None,
            })
    }

    fn action(&self, name: &str) -> Option<&ActionEntry> {
        self.actions
            .iter()
            .find(|entry| entry.meta.wire_name == name)
    }
}

/// The first problem of one description.
fn check(described: &Described, known: &Known<'_>) -> Result<(), String> {
    let resource = &described.resource;
    let namespace = described.namespace;
    missing_nl(resource)?;
    if let Some(kind) = &resource.audit_target {
        target_kind_known(kind, known.extensions)?;
    }
    let Some(index) = &resource.index else {
        return Err("missing index".to_owned());
    };
    let read = read_of(index.read, namespace, known)?;
    let root = read.output;
    let output_props = properties(root, root);
    let paged = ["items", "total", "page", "per_page"]
        .iter()
        .all(|member| output_props.contains(*member));
    let list = namespace.is_none() && output_props.contains("items");
    if !paged && !list {
        return Err(format!("index read {} is not paged", index.read));
    }
    let item = item_properties(root);
    member_in(resource.record_key, &item, index.read)?;
    table(index, &item, read.input, namespace, known, resource, false)?;
    if let Some(form) = &resource.create {
        form_ok(form, namespace, known)?;
    }
    if let Some(detail) = &resource.detail {
        let Some(title) = resource.title else {
            return Err("missing title".to_owned());
        };
        let facts = read_of(detail.read, namespace, known)?;
        if !properties(facts.input, facts.input).contains(detail.key_input) {
            return Err(format!(
                "{} is not an input of {}",
                detail.key_input, detail.read
            ));
        }
        let record = properties(facts.output, facts.output);
        member_in(title, &record, detail.read)?;
        let mut tabs: Vec<&str> = Vec::new();
        for (handle, _, _) in &detail.tabs {
            if tabs.contains(handle) {
                return Err(format!("duplicate tab {handle}"));
            }
            tabs.push(handle);
        }
        for control in &detail.header_controls {
            control_ok(control, namespace, known, resource, Place::DETAIL_HEADER)?;
        }
        for (member, _) in &detail.badges {
            member_in(member, &record, detail.read)?;
        }
        for section in detail.all_sections() {
            match section {
                Section::Fields { columns, .. } => {
                    for column in columns {
                        column_ok(column, &record, detail.read)?;
                    }
                }
                Section::Checklist { member, .. }
                | Section::List { member, .. }
                | Section::Table { member, .. } => member_in(member, &record, detail.read)?,
                Section::Related { table: related, .. } => {
                    let facts = read_of(related.read, namespace, known)?;
                    let item = item_properties(facts.output);
                    table(
                        related,
                        &item,
                        facts.input,
                        namespace,
                        known,
                        resource,
                        true,
                    )?;
                }
                Section::Form(form) => form_ok(form, namespace, known)?,
            }
        }
    }
    Ok(())
}

/// Which references a control can resolve where it is placed: a row control has the row, a control
/// on a detail screen (its header, a related table) has the record.
#[derive(Clone, Copy)]
struct Place {
    row: bool,
    record: bool,
}

impl Place {
    const DETAIL_HEADER: Place = Place {
        row: false,
        record: true,
    };
}

/// The checks of a table over the read whose items have `item` and whose input is `input`;
/// `on_detail` for a related table on a detail screen.
#[allow(clippy::too_many_arguments)]
fn table(
    table: &Table,
    item: &BTreeSet<String>,
    input: &Value,
    namespace: Option<&'static str>,
    known: &Known<'_>,
    resource: &Resource,
    on_detail: bool,
) -> Result<(), String> {
    let inputs = properties(input, input);
    let input_ok = |key: &str| -> Result<(), String> {
        if inputs.contains(key) {
            Ok(())
        } else {
            Err(format!("{key} is not an input of {}", table.read))
        }
    };
    for (key, _) in &table.input {
        input_ok(key)?;
    }
    if table.search.is_some() {
        input_ok("q")?;
    }
    if table.sort.is_some() {
        input_ok("sort")?;
    }
    for filter in &table.filters {
        input_ok(filter.input_key())?;
        if let Some(options) = &filter.options {
            options_ok(options, namespace, known)?;
        }
    }
    for column in &table.columns {
        column_ok(column, item, table.read)?;
    }
    let row = Place {
        row: true,
        record: on_detail,
    };
    let header = Place {
        row: false,
        record: on_detail,
    };
    for control in &table.row_controls {
        control_ok(control, namespace, known, resource, row)?;
    }
    for control in &table.header_controls {
        control_ok(control, namespace, known, resource, header)?;
    }
    Ok(())
}

/// The checks of the options of a filter or a select field: an enumeration family the
/// descriptions know, a read whose items have the `value` and `label` members and whose input
/// takes the fixed members.
fn options_ok(
    options: &Options,
    namespace: Option<&'static str>,
    known: &Known<'_>,
) -> Result<(), String> {
    match options {
        Options::Enum(family) if enum_values(family).is_empty() => {
            Err(format!("unknown enum family {family}"))
        }
        Options::Read {
            name,
            input,
            value,
            label,
        } => {
            let read = read_of(name, namespace, known)?;
            let items = item_properties(read.output);
            member_in(value, &items, name)?;
            member_in(label, &items, name)?;
            let inputs = properties(read.input, read.input);
            match input.iter().find(|(key, _)| !inputs.contains(*key)) {
                Some((key, _)) => Err(format!("{key} is not an input of {name}")),
                None => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

fn column_ok(
    column: &super::resource::Column,
    members: &BTreeSet<String>,
    read: &str,
) -> Result<(), String> {
    for member in column.members() {
        member_in(member, members, read)?;
    }
    Ok(())
}

/// The checks of a control placed at `place`: its actions, its `needs` (for `create`, against the
/// create form's action), the input keys it sends (against every action it may dispatch), the row
/// and record references it can resolve there, and its form.
fn control_ok(
    control: &Control,
    namespace: Option<&'static str>,
    known: &Known<'_>,
    resource: &Resource,
    place: Place,
) -> Result<(), String> {
    let mut actions = control.actions();
    if matches!(control.kind, ControlKind::Create) {
        let Some(form) = &resource.create else {
            return Err("missing create form".to_owned());
        };
        actions.push(form.action);
    }
    for action in actions {
        let entry = action_of(action, namespace, known)?;
        if let Some(needs) = &control.needs {
            for need in needs {
                if !entry.meta.needs.contains(need) {
                    return Err(format!(
                        "needs {} is not a need of {action}",
                        permission_wire(need)
                    ));
                }
            }
        }
        // The create form's own fields are checked with the form; `create` sends no input.
        if matches!(control.kind, ControlKind::Create) {
            continue;
        }
        // A `by` control leaves out the members named like the values of its other actions, as
        // the admin does.
        let others: Vec<&str> = control
            .by
            .iter()
            .flat_map(|(_, by)| by.iter())
            .filter(|(_, other)| *other != action)
            .map(|(value, _)| *value)
            .collect();
        let inputs = properties(&entry.input_schema, &entry.input_schema);
        if let Some((key, _)) = control
            .input
            .iter()
            .find(|(key, _)| !others.contains(key) && !inputs.contains(*key))
        {
            return Err(format!("{key} is not an input of {action}"));
        }
    }
    for (_, value) in &control.input {
        match value {
            Ref::Row(member) if !place.row => {
                return Err(format!(
                    "row member {member} is read by a control without a row"
                ));
            }
            Ref::Record(member) if !place.record => {
                return Err(format!(
                    "record member {member} is read by a control outside a detail"
                ));
            }
            _ => {}
        }
    }
    if let Some(form) = &control.form {
        form_ok(form, namespace, known)?;
    }
    Ok(())
}

fn form_ok(form: &Form, namespace: Option<&'static str>, known: &Known<'_>) -> Result<(), String> {
    let entry = action_of(form.action, namespace, known)?;
    let root = &entry.input_schema;
    if form.version.is_some() && !properties(root, root).contains("base_version") {
        return Err(format!("base_version is not an input of {}", form.action));
    }
    fields_ok(
        &form.fields,
        root,
        &[root],
        "",
        form.action,
        namespace,
        known,
    )
}

/// The checks of form fields whose input keys are members of the objects `schemas` describe (the
/// action's input, a struct or the items of a list), with `prefix` naming the enclosing fields.
fn fields_ok(
    fields: &[FormField],
    root: &Value,
    schemas: &[&Value],
    prefix: &str,
    action: &str,
    namespace: Option<&'static str>,
    known: &Known<'_>,
) -> Result<(), String> {
    let inputs: BTreeSet<String> = schemas
        .iter()
        .flat_map(|schema| properties(root, schema))
        .collect();
    for field in fields {
        if let FieldKind::Type(field_type @ (FieldType::RichText | FieldType::Blocks)) = field.kind
        {
            return Err(format!(
                "field type {} is not allowed in a resource form",
                field_type.wire()
            ));
        }
        let first = field.input.split('.').next().unwrap_or(field.input);
        if !inputs.contains(first) {
            return Err(format!(
                "{prefix}{} is not an input of {action}",
                field.input
            ));
        }
        if let Some(options) = &field.options {
            options_ok(options, namespace, known)?;
        }
        if !field.items.is_empty() {
            let is_struct = matches!(field.kind, FieldKind::Type(FieldType::Struct));
            let items: Vec<&Value> = schemas
                .iter()
                .flat_map(|schema| nested_schemas(root, schema, first, is_struct))
                .collect();
            let prefix = format!("{prefix}{first}.");
            fields_ok(
                &field.items,
                root,
                &items,
                &prefix,
                action,
                namespace,
                known,
            )?;
        }
    }
    Ok(())
}

fn read_of<'a>(
    name: &str,
    namespace: Option<&'static str>,
    known: &'a Known<'_>,
) -> Result<ReadFacts<'a>, String> {
    let Some(read) = known.read(name) else {
        return Err(format!("unknown read {name}"));
    };
    if namespace.is_none() && read.namespace.is_some() {
        return Err(format!("read {name} belongs to another namespace"));
    }
    Ok(read)
}

fn action_of<'a>(
    name: &str,
    namespace: Option<&'static str>,
    known: &'a Known<'_>,
) -> Result<&'a ActionEntry, String> {
    let Some(entry) = known.action(name) else {
        return Err(format!("unknown action {name}"));
    };
    if entry.namespace != namespace {
        return Err(format!("action {name} belongs to another namespace"));
    }
    Ok(entry)
}

fn member_in(member: &str, members: &BTreeSet<String>, read: &str) -> Result<(), String> {
    let first = member.split('.').next().unwrap_or(member);
    if members.contains(first) {
        Ok(())
    } else {
        Err(format!("{member} is not a member of {read}"))
    }
}

/// The first problem of a leaf slot: a label without Dutch, a content type the schema does not
/// register, a resource the extension does not have, an input its index read does not take, a
/// card limit outside 1 to 20.
fn slot_ok(
    slot: &LeafSlot,
    extension: &ExtensionInfo,
    known: &Known<'_>,
    content_type: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let none = |_: &str| None;
    let cx = Cx {
        language: None,
        action: &none,
        enums: &enum_values,
    };
    if let Some(english) = first_missing(&slot.json(extension.namespace, &cx)) {
        return Err(format!("missing nl text \"{english}\""));
    }
    if slot.content_type_handles().is_empty() {
        return Err("missing content type".to_owned());
    }
    if let Some(unknown) = slot
        .content_type_handles()
        .iter()
        .find(|handle| !content_type(handle))
    {
        return Err(format!("unknown content type {unknown}"));
    }
    let Some(name) = slot.resource_name() else {
        return Err("missing resource".to_owned());
    };
    let Some(resource) = extension
        .resources
        .iter()
        .find(|resource| resource.name() == name)
    else {
        return Err(format!("unknown resource {name}"));
    };
    if let Some(index) = &resource.index
        && let Some(read) = known.read(index.read)
    {
        let inputs = properties(read.input, read.input);
        if let Some(key) = slot
            .read_inputs()
            .into_iter()
            .find(|key| !inputs.contains(*key))
        {
            return Err(format!("{key} is not an input of {}", index.read));
        }
    }
    if let Some(limit) = slot.set_limit()
        && !(1..=20).contains(&limit)
    {
        return Err(format!("limit {limit} is not between 1 and 20"));
    }
    Ok(())
}

fn target_kind_known(kind: &TargetKind, extensions: &Extensions) -> Result<(), String> {
    if matches!(kind, TargetKind::Extension(_)) && !extensions.knows_target_kind(kind) {
        return Err(format!("unknown audit target kind {}", kind.as_str()));
    }
    Ok(())
}

/// The first text of a description given as a `Label` without `nl`.
fn missing_nl(resource: &Resource) -> Result<(), String> {
    let none = |_: &str| None;
    let cx = Cx {
        language: None,
        action: &none,
        enums: &enum_values,
    };
    let canonical = resource.json(None, &cx);
    match first_missing(&canonical) {
        Some(english) => Err(format!("missing nl text \"{english}\"")),
        None => Ok(()),
    }
}

/// The English text of the first unresolved text `{ "text": { "en", "nl": null } }` in a value.
fn first_missing(value: &Value) -> Option<String> {
    match value {
        Value::Object(object) => {
            if let Some(Value::Object(text)) = object.get("text")
                && text.get("nl").is_some_and(Value::is_null)
                && let Some(Value::String(english)) = text.get("en")
            {
                return Some(english.clone());
            }
            object.values().find_map(first_missing)
        }
        Value::Array(items) => items.iter().find_map(first_missing),
        _ => None,
    }
}

/// The schema a `$ref` of the form `#/$defs/<name>` points to, within `root`.
fn resolve<'a>(root: &'a Value, schema: &'a Value) -> &'a Value {
    let mut current = schema;
    for _ in 0..16 {
        let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
            break;
        };
        let Some(name) = reference.strip_prefix("#/$defs/") else {
            break;
        };
        match root.get("$defs").and_then(|defs| defs.get(name)) {
            Some(next) => current = next,
            None => break,
        }
    }
    current
}

/// The property names of an object schema, through `$ref`, `anyOf`, `oneOf` and `allOf`.
fn properties(root: &Value, schema: &Value) -> BTreeSet<String> {
    let schema = resolve(root, schema);
    let mut out: BTreeSet<String> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default();
    for combinator in ["anyOf", "oneOf", "allOf"] {
        if let Some(variants) = schema.get(combinator).and_then(Value::as_array) {
            for variant in variants {
                out.extend(properties(root, variant));
            }
        }
    }
    out
}

/// The object schemas for a struct or the rows of a list, through references and combinators.
fn nested_schemas<'a>(
    root: &'a Value,
    schema: &'a Value,
    key: &str,
    is_struct: bool,
) -> Vec<&'a Value> {
    fn items_of<'a>(root: &'a Value, schema: &'a Value, out: &mut Vec<&'a Value>) {
        let schema = resolve(root, schema);
        if let Some(item) = schema.get("items") {
            out.push(item);
        }
        for combinator in ["anyOf", "oneOf", "allOf"] {
            for variant in schema
                .get(combinator)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                items_of(root, variant, out);
            }
        }
    }
    let schema = resolve(root, schema);
    let mut out = Vec::new();
    if let Some(property) = schema.get("properties").and_then(|props| props.get(key)) {
        if is_struct {
            out.push(property);
        } else {
            items_of(root, property, &mut out);
        }
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        for variant in schema
            .get(combinator)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            out.extend(nested_schemas(root, variant, key, is_struct));
        }
    }
    out
}

/// The property names of the items of a read's output `{ items: [...] }`.
fn item_properties(output: &Value) -> BTreeSet<String> {
    let schema = resolve(output, output);
    let Some(items) = schema
        .get("properties")
        .and_then(|props| props.get("items"))
    else {
        return BTreeSet::new();
    };
    let items = resolve(output, items);
    match items.get("items") {
        Some(item) => properties(output, item),
        None => BTreeSet::new(),
    }
}

/// Whether a JSON value holds a text with a `text` member: only extension texts do.
#[cfg(test)]
fn has_text_member(value: &Value) -> bool {
    match value {
        Value::Object(object) => {
            object.contains_key("text") && !object.contains_key("tone")
                || object.values().any(has_text_member)
        }
        Value::Array(items) => items.iter().any(has_text_member),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_schema() -> Value {
        json!({
            "$defs": {
                "Variant": { "type": "object", "properties": { "id": {}, "sku": {}, "price": {} } }
            },
            "type": "object",
            "properties": {
                "items": { "type": "array", "items": { "$ref": "#/$defs/Variant" } },
                "total": {}, "page": {}, "per_page": {}
            }
        })
    }

    #[test]
    fn the_audit_filter_order_holds_every_core_code_once() {
        let mut listed: Vec<&str> = AUDIT_ACTION_ORDER.to_vec();
        listed.sort_unstable();
        let mut core: Vec<String> = crate::audit::AuditCode::ALL
            .iter()
            .map(|code| code.as_str().to_owned())
            .collect();
        core.sort_unstable();
        assert_eq!(listed, core);
    }

    #[test]
    fn the_members_of_a_page_resolve_through_defs() {
        let output = page_schema();
        let item = item_properties(&output);
        assert!(item.contains("sku"));
        assert!(member_in("sku", &item, "shop_variant_list").is_ok());
        assert_eq!(
            member_in("nmae", &item, "broken_item_list"),
            Err("nmae is not a member of broken_item_list".to_owned())
        );
        let nullable = json!({
            "$defs": { "A": { "properties": { "x": {} } } },
            "anyOf": [{ "$ref": "#/$defs/A" }, { "type": "null" }]
        });
        assert!(properties(&nullable, &nullable).contains("x"));
    }

    #[test]
    fn the_first_label_without_dutch_is_found() {
        let value = json!({ "a": [{ "text": { "en": "Name", "nl": null } }] });
        assert_eq!(first_missing(&value), Some("Name".to_owned()));
        assert!(first_missing(&json!({ "text": { "en": "A", "nl": "B" } })).is_none());
        assert!(has_text_member(&json!({ "x": { "text": "A" } })));
    }

    #[test]
    fn a_capability_or_leaf_action_is_held_on_some_site() {
        use crate::auth::{Capability, LeafAction, SiteAccess};
        let summary = AccessSummary {
            sites: vec![SiteAccess {
                site: "demo-en".into(),
                site_group: "demo".into(),
                leaf_actions: vec![LeafAction::View],
                capabilities: vec![Capability::RedirectsView],
                panels: Vec::new(),
            }],
            capabilities: vec![],
        };
        use crate::action::Permission;
        assert!(holds(&Permission::Leaf(LeafAction::View), &summary, None));
        assert!(!holds(
            &Permission::Leaf(LeafAction::Delete),
            &summary,
            None
        ));
        assert!(holds(
            &Permission::Capability(Capability::RedirectsView),
            &summary,
            Some("demo-en")
        ));
        assert!(!holds(
            &Permission::Capability(Capability::RedirectsView),
            &summary,
            Some("demo-nl")
        ));
        assert!(holds(&Permission::SelfService, &summary, None));
    }
}

//! The read `extension_list`: what each registered extension registers, so a person or an agent can
//! see what an extension may do before trusting it. Any principal may run it: it describes code and
//! holds no record. Listing an extension grants nothing; every action and read it lists is still
//! authorized on its own when called.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Error, Permission, Read, ReadCx, ReadMeta};
use crate::auth::LeafAction;

/// The input of `extension_list`: no fields (`{}`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct ExtensionList {}

/// What `extension_list` returns: one item per registered extension, in registration order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ExtensionListView {
    /// The registered extensions, in registration order.
    pub items: Vec<ExtensionView>,
}

/// One registered extension and what it registers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ExtensionView {
    /// The namespace that prefixes every key the extension registers: `"shop"`.
    pub namespace: String,
    /// The extension's label: one member per language, `{ "en": …, "nl": … }`.
    pub label: BTreeMap<String, String>,
    /// The extension's crate version.
    pub version: String,
    /// Its actions, sorted by wire name.
    pub actions: Vec<ExtensionActionView>,
    /// Its reads, sorted by name.
    pub reads: Vec<ExtensionReadView>,
    /// Its capabilities, sorted by key.
    pub capabilities: Vec<ExtensionCapabilityView>,
    /// Its audit codes, sorted.
    pub audit_codes: Vec<String>,
    /// Its audit target kinds, sorted.
    pub target_kinds: Vec<String>,
    /// Its message keys, sorted.
    pub messages: Vec<String>,
    /// The handles of its admin resources (`<namespace>.<name>`), sorted.
    pub resources: Vec<String>,
    /// The handles of its leaf slots (`<namespace>.<name>`), sorted.
    pub slots: Vec<String>,
    /// The tables it declared, sorted.
    pub tables: Vec<String>,
}

/// One action of an extension, as its `META` declares it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ExtensionActionView {
    /// The wire name and MCP tool name, starting with the namespace and `_`.
    pub wire_name: String,
    /// The struct name.
    pub name: String,
    /// The permissions it is listed by: a leaf action (`"edit"`), a capability key, or
    /// `"self_service"` (the principal's own account or tokens).
    pub needs: Vec<String>,
    /// Whether only a user may run it: an agent token and an extension's own code are rejected.
    pub user_only: bool,
    /// Whether it has a generated CLI command.
    pub cli: bool,
    /// Whether it has a generated MCP tool.
    pub mcp: bool,
    /// Whether it carries the MCP annotation `destructiveHint`.
    pub destructive: bool,
    /// The audit code of its entries: `"shop.variant_created"`.
    pub audit_code: String,
}

/// One read of an extension, as its `META` declares it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ExtensionReadView {
    /// The read's name and MCP tool name, starting with the namespace and `_`.
    pub name: String,
    /// As [`ExtensionActionView::needs`].
    pub needs: Vec<String>,
    /// Whether it has a generated CLI command.
    pub cli: bool,
    /// Whether it has a generated MCP tool.
    pub mcp: bool,
}

/// One capability of an extension.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ExtensionCapabilityView {
    /// The capability key, starting with the namespace and `.`: `"shop.variants.manage"`.
    pub key: String,
    /// `install` or `site`.
    pub scope: CapabilityScope,
    /// The token scope that carries the capability; `null` when no agent token carries it.
    pub token_with: Option<LeafAction>,
}

/// Where a capability is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CapabilityScope {
    /// Through any assignment.
    Install,
    /// Per site.
    Site,
}

/// The wire form of a permission of `META.needs`.
fn need(permission: &Permission) -> String {
    match permission {
        Permission::Leaf(action) => action.to_string(),
        Permission::Capability(capability) => capability.as_str().to_owned(),
        Permission::SelfService => "self_service".to_owned(),
    }
}

fn sorted(mut texts: Vec<String>) -> Vec<String> {
    texts.sort();
    texts
}

/// `extension_list`: any principal.
impl Read for ExtensionList {
    type Output = ExtensionListView;
    const META: ReadMeta = ReadMeta {
        name: "extension_list",
        struct_name: "ExtensionList",
        title: "List the extensions",
        description: "Lists every registered extension with what it registers: its actions and \
                      reads with the permissions they need, its capabilities with the token \
                      scope that carries each, its audit codes, target kinds, message keys, admin \
                      resources, leaf slots and tables. Listing an extension grants nothing.",
        needs: &[],
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<ExtensionListView, Error> {
        let items = cx
            .extensions()
            .iter()
            .map(|extension| {
                let ns = extension.namespace;
                let mut actions: Vec<ExtensionActionView> = extension
                    .actions
                    .iter()
                    .map(|meta| ExtensionActionView {
                        wire_name: meta.wire_name.to_owned(),
                        name: meta.name.to_owned(),
                        needs: meta.needs.iter().map(need).collect(),
                        user_only: meta.user_only,
                        cli: meta.cli,
                        mcp: meta.mcp,
                        destructive: meta.destructive,
                        audit_code: meta.audit_code.to_owned(),
                    })
                    .collect();
                actions.sort_by(|a, b| a.wire_name.cmp(&b.wire_name));
                let mut reads: Vec<ExtensionReadView> = extension
                    .reads
                    .iter()
                    .map(|meta| ExtensionReadView {
                        name: meta.name.to_owned(),
                        needs: meta.needs.iter().map(need).collect(),
                        cli: meta.cli,
                        mcp: meta.mcp,
                    })
                    .collect();
                reads.sort_by(|a, b| a.name.cmp(&b.name));
                let mut capabilities: Vec<ExtensionCapabilityView> = extension
                    .capabilities
                    .iter()
                    .map(|(capability, _)| ExtensionCapabilityView {
                        key: capability.key().to_owned(),
                        scope: if capability.is_scoped() {
                            CapabilityScope::Site
                        } else {
                            CapabilityScope::Install
                        },
                        token_with: capability.token_scope(),
                    })
                    .collect();
                capabilities.sort_by(|a, b| a.key.cmp(&b.key));
                ExtensionView {
                    namespace: ns.to_owned(),
                    label: extension
                        .label
                        .languages()
                        .map(|(language, text)| (language.to_owned(), text.to_owned()))
                        .collect(),
                    version: extension.version.to_owned(),
                    actions,
                    reads,
                    capabilities,
                    audit_codes: sorted(
                        extension
                            .audit_codes
                            .iter()
                            .map(|(code, _)| (*code).to_owned())
                            .collect(),
                    ),
                    target_kinds: sorted(
                        extension
                            .target_kinds
                            .iter()
                            .map(|(kind, _)| kind.as_str().to_owned())
                            .collect(),
                    ),
                    messages: sorted(
                        extension
                            .messages
                            .iter()
                            .map(|(key, _)| (*key).to_owned())
                            .collect(),
                    ),
                    resources: sorted(
                        extension
                            .resources
                            .iter()
                            .map(|resource| format!("{ns}.{}", resource.name()))
                            .collect(),
                    ),
                    slots: sorted(
                        extension
                            .slots
                            .iter()
                            .map(|slot| format!("{ns}.{}", slot.name()))
                            .collect(),
                    ),
                    tables: sorted(
                        extension
                            .tables
                            .iter()
                            .map(|table| (*table).to_owned())
                            .collect(),
                    ),
                }
            })
            .collect();
        Ok(ExtensionListView { items })
    }
}

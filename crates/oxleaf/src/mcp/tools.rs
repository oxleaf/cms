//! The tool set of a principal and the tool definitions.
//!
//! The tool set is computed from the two registries for every `tools/list` and every `tools/call`;
//! the MCP server keeps no list of its own, so an action added to the registry gets its tool
//! without a change here:
//!
//! 1. every action entry with `meta.mcp`, without `meta.user_only`, for which `Access` says the
//!    principal holds at least one permission of `meta.needs` on at least one site;
//! 2. every read entry with `meta.mcp` (and without `meta.user_only`) whose `meta.needs` is empty
//!    (`schema_describe`, `extension_list` and `strings_missing`) or holds a permission the principal has
//!    somewhere: `view` for `leaf_get`, `leaf_search` and `tree_list`, `assets.view` for
//!    `asset_list` and `asset_get`, `assets.upload` for `upload_url`, and an extension's read by its
//!    own `meta.needs`, as an action.
//!    Only the reads that are registered appear.
//!
//! What the principal holds is read once per computation, from `Access::summary`: the sites it
//! may access with their leaf actions and scoped capabilities, and its install-wide capabilities.
//! For an agent token that is the intersection of its scopes and its owner's permissions now.

use std::borrow::Cow;
use std::sync::Arc;

use rmcp::model::{JsonObject, MetaObject, Tool, ToolAnnotations};
use serde_json::{Map, Value};

use crate::action::{
    ActionEntry, ActionRegistry, Actor, Permission, Principal, Read, ReadEntry, ReadRegistry,
};
use crate::asset::UploadUrl;
use crate::auth::{Access, AccessSummary};

/// The `_meta` key of an action tool: the action's struct name.
pub(crate) const META_ACTION: &str = "oxleaf/action";
/// The `_meta` key of a read tool: the read's name.
pub(crate) const META_READ: &str = "oxleaf/read";

/// One tool of a principal's tool set: an action or a read of the registries.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ToolEntry<'a> {
    Action(&'a ActionEntry),
    Read(&'a ReadEntry),
}

impl ToolEntry<'_> {
    /// The tool's name: the wire name of the action or the read.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            ToolEntry::Action(entry) => entry.meta.wire_name,
            ToolEntry::Read(entry) => entry.meta.name,
        }
    }

    /// The tool definition: `name`, `title`, `description`, `inputSchema` unchanged, `annotations`
    /// and `_meta`; no `outputSchema` in the beta.
    pub(crate) fn definition(&self) -> Tool {
        let (title, description, input_schema, annotations, meta) = match self {
            ToolEntry::Action(entry) => (
                entry.meta.title,
                entry.meta.description,
                &entry.input_schema,
                ToolAnnotations::new()
                    .read_only(false)
                    .destructive(entry.meta.destructive)
                    .open_world(false),
                (META_ACTION, entry.meta.name),
            ),
            ToolEntry::Read(entry) => (
                entry.meta.title,
                entry.meta.description,
                &entry.input_schema,
                read_annotations(entry.meta.name),
                (META_READ, entry.meta.name),
            ),
        };
        let mut meta_object = MetaObject::new();
        meta_object.0.insert(meta.0.to_owned(), Value::from(meta.1));
        Tool::new(
            Cow::Borrowed(self.name()),
            Cow::Borrowed(description),
            Arc::new(schema_object(input_schema)),
        )
        .with_title(title)
        .with_annotations(annotations)
        .with_meta(meta_object)
    }
}

/// The annotations of a read tool: read-only, except `upload_url`. That read reserves an upload and
/// hands out a URL that stores a file, so a client must not run it unasked as a read-only tool.
fn read_annotations(name: &str) -> ToolAnnotations {
    if name == UploadUrl::META.name {
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .open_world(false)
    } else {
        ToolAnnotations::new().read_only(true)
    }
}

/// An input schema as the JSON object a tool definition carries. The registries generate every
/// input schema as an object; anything else would be a defect of the registry, and is carried as an
/// empty object rather than a panic.
fn schema_object(schema: &Value) -> JsonObject {
    match schema {
        Value::Object(object) => object.clone(),
        _ => Map::new(),
    }
}

/// The tool set of `principal` for `tools/list`, sorted by name in byte order.
pub(crate) async fn tool_set<'a>(
    actions: &'a ActionRegistry,
    reads: &'a ReadRegistry,
    access: &Access,
    principal: &Principal,
) -> Vec<ToolEntry<'a>> {
    let held = Held {
        summary: access.summary(principal).await,
        user_actor: matches!(principal.actor(), Actor::User { .. }),
    };
    let mut tools: Vec<ToolEntry<'a>> = actions
        .all()
        .iter()
        .filter(|entry| entry.meta.mcp && !entry.meta.user_only)
        .filter(|entry| held.any(entry.meta.needs))
        .map(ToolEntry::Action)
        .chain(
            reads
                .all()
                .iter()
                .filter(|entry| entry.meta.mcp && !entry.meta.user_only)
                .filter(|entry| entry.meta.needs.is_empty() || held.any(entry.meta.needs))
                .map(ToolEntry::Read),
        )
        .collect();
    tools.sort_by(|a, b| a.name().as_bytes().cmp(b.name().as_bytes()));
    tools
}

/// What a principal holds, as one summary read.
struct Held {
    summary: AccessSummary,
    /// A user actor holds `Permission::SelfService` (its own account and tokens); a token never.
    user_actor: bool,
}

impl Held {
    /// Whether the principal holds at least one of `needs` on at least one site.
    fn any(&self, needs: &[Permission]) -> bool {
        needs.iter().any(|need| self.holds(*need))
    }

    fn holds(&self, need: Permission) -> bool {
        match need {
            Permission::Leaf(action) => self
                .summary
                .sites
                .iter()
                .any(|site| site.leaf_actions.contains(&action)),
            Permission::Capability(capability) if capability.is_scoped() => self
                .summary
                .sites
                .iter()
                .any(|site| site.capabilities.contains(&capability)),
            Permission::Capability(capability) => self.summary.capabilities.contains(&capability),
            Permission::SelfService => self.user_actor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Capability, LeafAction, SiteAccess};

    fn site(
        handle: &str,
        leaf_actions: Vec<LeafAction>,
        capabilities: Vec<Capability>,
    ) -> SiteAccess {
        SiteAccess {
            site: handle.to_owned(),
            site_group: "group".to_owned(),
            leaf_actions,
            capabilities,
            panels: Vec::new(),
        }
    }

    #[test]
    fn a_permission_is_held_when_one_site_or_the_install_holds_it() {
        let held = Held {
            summary: AccessSummary {
                sites: vec![
                    site("a", vec![LeafAction::View], Vec::new()),
                    site(
                        "b",
                        vec![LeafAction::View, LeafAction::Edit],
                        vec![Capability::RedirectsView],
                    ),
                ],
                capabilities: vec![Capability::AssetsView],
            },
            user_actor: false,
        };

        assert!(held.any(&[Permission::Leaf(LeafAction::Edit)]));
        assert!(held.any(&[
            Permission::Leaf(LeafAction::Publish),
            Permission::Leaf(LeafAction::View),
        ]));
        assert!(!held.any(&[Permission::Leaf(LeafAction::Publish)]));
        assert!(held.any(&[Permission::Capability(Capability::RedirectsView)]));
        assert!(!held.any(&[Permission::Capability(Capability::RedirectsManage)]));
        assert!(held.any(&[Permission::Capability(Capability::AssetsView)]));
        assert!(!held.any(&[Permission::Capability(Capability::AssetsUpload)]));
        // A token holds no self service, and nothing is held of an empty list.
        assert!(!held.any(&[Permission::SelfService]));
        assert!(!held.any(&[]));
    }

    #[test]
    fn a_user_actor_holds_self_service() {
        let held = Held {
            summary: AccessSummary {
                sites: Vec::new(),
                capabilities: Vec::new(),
            },
            user_actor: true,
        };

        assert!(held.any(&[Permission::SelfService]));
    }
}

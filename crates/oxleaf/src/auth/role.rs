//! Roles in code: the leaf actions, the capabilities, the `Role` a site registers with
//! `ox.role(…)`, boot check 4 and the registry of the roles an app booted with.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::schema::humanize;

/// The languages a role's label and description may name: the admin languages.
pub(crate) const ADMIN_LANGUAGES: [&str; 2] = ["en", "nl"];

/// What a principal may do with a leaf on a site. The wire form is the lower-case name; the order
/// of the variants is the order lists of leaf actions use.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum LeafAction {
    /// `view`: see the leaf.
    View,
    /// `edit`: change the leaf's draft, shared values included.
    Edit,
    /// `translate`: change the leaf's draft where the save changes no shared value; `edit` allows
    /// everything it does.
    Translate,
    /// `publish`: publish, unpublish and schedule the leaf.
    Publish,
    /// `delete`: move the leaf and its subtree to the trash and restore them.
    Delete,
    /// `move`: move the leaf to another parent or reorder it among its siblings.
    Move,
}

impl LeafAction {
    /// Every leaf action, in declaration order.
    pub const ALL: [LeafAction; 6] = [
        LeafAction::View,
        LeafAction::Edit,
        LeafAction::Translate,
        LeafAction::Publish,
        LeafAction::Delete,
        LeafAction::Move,
    ];

    /// The wire form: `view`, `edit`, `translate`, `publish`, `delete`, `move`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            LeafAction::View => "view",
            LeafAction::Edit => "edit",
            LeafAction::Translate => "translate",
            LeafAction::Publish => "publish",
            LeafAction::Delete => "delete",
            LeafAction::Move => "move",
        }
    }
}

impl fmt::Display for LeafAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LeafAction {
    type Err = UnknownWireForm;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        LeafAction::ALL
            .into_iter()
            .find(|action| action.as_str() == text)
            .ok_or_else(|| UnknownWireForm(text.to_owned()))
    }
}

/// A permission that is not a leaf action. A scoped capability is held on the sites an assignment
/// covers; an install-wide one is held through any assignment. Lists of capabilities have the core
/// ones in the order of the variants, then the extension ones in registration order.
///
/// The wire form of a core capability is its key (`users.manage`); that of an extension capability
/// is the key it was declared with (`shop.variants.manage`). Reading a key back needs the
/// registered set, so the JSON form reads only the core keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// `redirects.view`, scoped.
    RedirectsView,
    /// `redirects.manage`, scoped.
    RedirectsManage,
    /// `assets.view`, install-wide.
    AssetsView,
    /// `assets.upload`, install-wide.
    AssetsUpload,
    /// `assets.edit`, install-wide.
    AssetsEdit,
    /// `assets.delete`, install-wide.
    AssetsDelete,
    /// `users.manage`, install-wide.
    UsersManage,
    /// `audit.view`, install-wide.
    AuditView,
    /// `tokens.manage_all`, install-wide.
    TokensManageAll,
    /// `trash.empty`, install-wide; a user actor only.
    TrashEmpty,
    /// A capability an extension declares: its key, scoped or install-wide as declared.
    Extension(ExtensionCapability),
}

impl Capability {
    /// Every core capability, in declaration order. Extension capabilities are not among them.
    pub const ALL: [Capability; 10] = [
        Capability::RedirectsView,
        Capability::RedirectsManage,
        Capability::AssetsView,
        Capability::AssetsUpload,
        Capability::AssetsEdit,
        Capability::AssetsDelete,
        Capability::UsersManage,
        Capability::AuditView,
        Capability::TokensManageAll,
        Capability::TrashEmpty,
    ];

    /// The wire form, such as `users.manage`, or an extension capability's key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Capability::RedirectsView => "redirects.view",
            Capability::RedirectsManage => "redirects.manage",
            Capability::AssetsView => "assets.view",
            Capability::AssetsUpload => "assets.upload",
            Capability::AssetsEdit => "assets.edit",
            Capability::AssetsDelete => "assets.delete",
            Capability::UsersManage => "users.manage",
            Capability::AuditView => "audit.view",
            Capability::TokensManageAll => "tokens.manage_all",
            Capability::TrashEmpty => "trash.empty",
            Capability::Extension(capability) => capability.key,
        }
    }

    /// Whether the capability is held per site: `redirects.*`, and an extension capability declared
    /// with [`ExtensionCapability::scoped`]. The others are install-wide.
    #[must_use]
    pub const fn is_scoped(self) -> bool {
        match self {
            Capability::RedirectsView | Capability::RedirectsManage => true,
            Capability::Extension(capability) => capability.scoped,
            _ => false,
        }
    }

    /// The core capability with this key; `None` for any other text, an extension key included.
    #[must_use]
    pub fn core(key: &str) -> Option<Capability> {
        Capability::ALL
            .into_iter()
            .find(|capability| capability.as_str() == key)
    }
}

impl From<ExtensionCapability> for Capability {
    fn from(capability: ExtensionCapability) -> Capability {
        Capability::Extension(capability)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = UnknownWireForm;

    /// A core capability; an extension key is not one without the registered set.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Capability::core(text).ok_or_else(|| UnknownWireForm(text.to_owned()))
    }
}

impl Serialize for Capability {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Capability {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Capability::core(&key).ok_or_else(|| serde::de::Error::custom(UnknownWireForm(key.clone())))
    }
}

impl schemars::JsonSchema for Capability {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Capability".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let core: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
        schemars::json_schema!({
            "description": "A core capability, or the key of an extension capability.",
            "anyOf": [
                { "type": "string", "enum": core },
                { "type": "string", "pattern": EXTENSION_CAPABILITY_PATTERN }
            ]
        })
    }
}

/// The form of an extension capability's key in the JSON Schemas: a namespace, then one or more
/// segments.
const EXTENSION_CAPABILITY_PATTERN: &str = "^[a-z][a-z0-9]{1,23}(\\.[a-z][a-z0-9_]*)+$";

/// A capability an extension declares, with its scope and the token scope that carries it. Built
/// in `const` context, so it can be named in `ActionMeta::needs`:
///
/// ```ignore
/// const MANAGE: ExtensionCapability = ExtensionCapability::install("shop.variants.manage")
///     .token_with(LeafAction::Edit);
/// ```
///
/// Two values are the same capability when their keys are equal; the declaration an extension
/// registers decides its scope and its token rule.
#[derive(Clone, Copy, Debug)]
pub struct ExtensionCapability {
    key: &'static str,
    scoped: bool,
    token: Option<LeafAction>,
}

impl ExtensionCapability {
    /// An install-wide capability: held through any assignment whose role has it. No token
    /// carries it unless [`token_with`](Self::token_with) says so.
    #[must_use]
    pub const fn install(key: &'static str) -> ExtensionCapability {
        ExtensionCapability {
            key,
            scoped: false,
            token: None,
        }
    }

    /// A scoped capability: held on the sites an assignment whose role has it covers, whatever its
    /// panel limit. No token carries it unless [`token_with`](Self::token_with) says so.
    #[must_use]
    pub const fn scoped(key: &'static str) -> ExtensionCapability {
        ExtensionCapability {
            key,
            scoped: true,
            token: None,
        }
    }

    /// An agent token carries the capability when its owner holds it and the token's scopes have
    /// this leaf action (`view`, `edit`, `publish` or `delete`): on at least one site for an
    /// install-wide capability, on the site for a scoped one.
    #[must_use]
    pub const fn token_with(self, scope: LeafAction) -> ExtensionCapability {
        ExtensionCapability {
            token: Some(scope),
            ..self
        }
    }

    /// The key, such as `shop.variants.manage`.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// Whether the capability is held per site.
    #[must_use]
    pub const fn is_scoped(&self) -> bool {
        self.scoped
    }

    /// The token scope that carries the capability; `None` when no token carries it.
    #[must_use]
    pub const fn token_scope(&self) -> Option<LeafAction> {
        self.token
    }
}

impl PartialEq for ExtensionCapability {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for ExtensionCapability {}

impl std::hash::Hash for ExtensionCapability {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

impl PartialOrd for ExtensionCapability {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ExtensionCapability {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key.cmp(other.key)
    }
}

/// A text that is not the wire form of a leaf action, a capability, an admin language, a theme or
/// a user status.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UnknownWireForm(pub String);

impl fmt::Display for UnknownWireForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown permission \"{}\"", self.0)
    }
}

impl std::error::Error for UnknownWireForm {}

/// A named set of leaf actions and capabilities, defined in the app's `oxleaf.rs` and fixed at
/// boot. Registered with `ox.role(role)`; roles keep their registration order.
///
/// ```ignore
/// ox.role(Role::new("manager").label("en", "Manager").allow([View, Edit, Publish]));
/// ```
///
/// Nothing is checked while the role is built: boot check 4 reports an invalid handle, a
/// duplicate handle and a label or description in a language other than `en` or `nl`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Role {
    handle: &'static str,
    /// `(language, text)` in declaration order; a later entry for a language wins.
    labels: Vec<(&'static str, &'static str)>,
    descriptions: Vec<(&'static str, &'static str)>,
    /// As declared, without `view` implied.
    actions: Vec<LeafAction>,
    capabilities: Vec<Capability>,
    /// Declared with `all_capabilities`: every capability registered at boot.
    all: bool,
}

impl Role {
    /// A role with this handle, no leaf action and no capability. The handle is a type handle
    /// (lowercase kebab-case, starting with a letter).
    #[must_use]
    pub fn new(handle: &'static str) -> Role {
        Role {
            handle,
            labels: Vec::new(),
            descriptions: Vec::new(),
            actions: Vec::new(),
            capabilities: Vec::new(),
            all: false,
        }
    }

    /// The label in one admin language (`"en"` or `"nl"`). Without an English label the role is
    /// labelled with its humanized handle (`edit-only` gives "Edit only"); another language falls
    /// back to English.
    #[must_use]
    pub fn label(mut self, language: &'static str, text: &'static str) -> Role {
        self.labels.push((language, text));
        self
    }

    /// The description in one admin language (`"en"` or `"nl"`); another language falls back to
    /// English.
    #[must_use]
    pub fn description(mut self, language: &'static str, text: &'static str) -> Role {
        self.descriptions.push((language, text));
        self
    }

    /// Adds leaf actions. A role that allows any leaf action also allows `view`.
    #[must_use]
    pub fn allow(mut self, actions: impl IntoIterator<Item = LeafAction>) -> Role {
        self.actions.extend(actions);
        self
    }

    /// Adds capabilities.
    #[must_use]
    pub fn capabilities(mut self, capabilities: impl IntoIterator<Item = Capability>) -> Role {
        self.capabilities.extend(capabilities);
        self
    }

    /// Every capability registered at boot: the ten core ones and every capability a registered
    /// extension declares.
    #[must_use]
    pub fn all_capabilities(mut self) -> Role {
        self.all = true;
        self
    }

    /// The five default roles, in this order: administrator, publisher, editor, translator, viewer.
    /// The administrator holds every capability registered at boot, those of the extensions
    /// included; the other four hold no extension capability.
    #[must_use]
    pub fn defaults() -> Vec<Role> {
        use Capability::{
            AssetsDelete, AssetsEdit, AssetsUpload, AssetsView, RedirectsManage, RedirectsView,
        };
        use LeafAction::{Delete, Edit, Move, Publish, Translate, View};

        vec![
            Role::new("administrator")
                .label("en", "Administrator")
                .allow([View, Edit, Publish, Delete, Move])
                .all_capabilities(),
            Role::new("publisher")
                .label("en", "Publisher")
                .allow([View, Edit, Publish, Delete, Move])
                .capabilities([
                    RedirectsView,
                    RedirectsManage,
                    AssetsView,
                    AssetsUpload,
                    AssetsEdit,
                    AssetsDelete,
                ]),
            Role::new("editor")
                .label("en", "Editor")
                .allow([View, Edit])
                .capabilities([RedirectsView, AssetsView, AssetsUpload, AssetsEdit]),
            Role::new("translator")
                .label("en", "Translator")
                .allow([View, Translate])
                .capabilities([AssetsView, AssetsEdit]),
            Role::new("viewer")
                .label("en", "Viewer")
                .allow([View])
                .capabilities([AssetsView]),
        ]
    }

    /// The default role `admin` of the test schemas: every leaf action and every capability.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn test_admin() -> Role {
        Role::new("admin")
            .allow(LeafAction::ALL)
            .capabilities(Capability::ALL)
    }
}

/// One error of boot check 4. Each names the role it is about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RoleError {
    /// The handle is not a type handle.
    InvalidHandle {
        /// The role's handle.
        role: String,
    },
    /// A second role with a handle already registered.
    Duplicate {
        /// The role's handle.
        role: String,
    },
    /// A label or description names a language other than `en` or `nl`.
    UnknownLanguage {
        /// The role's handle.
        role: String,
        /// The language the label or description names.
        language: String,
    },
    /// The role names an extension capability that no registered extension declares.
    UnknownCapability {
        /// The role's handle.
        role: String,
        /// The key of the undeclared capability.
        key: String,
    },
    /// No registered role holds `users.manage`, so nobody could manage users.
    NoUsersManage,
}

impl fmt::Display for RoleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoleError::InvalidHandle { role } => write!(
                f,
                "invalid role handle \"{role}\": role handles must be lowercase kebab-case"
            ),
            RoleError::Duplicate { role } => {
                write!(
                    f,
                    "duplicate role \"{role}\": the handle is registered twice"
                )
            }
            RoleError::UnknownLanguage { role, language } => write!(
                f,
                "unknown admin language \"{language}\" in role \"{role}\": labels and descriptions take en or nl"
            ),
            RoleError::UnknownCapability { role, key } => write!(
                f,
                "unknown capability {key} in role \"{role}\": no registered extension declares it"
            ),
            RoleError::NoUsersManage => f.write_str(
                "no role holds users.manage: register a role with Capability::UsersManage",
            ),
        }
    }
}

impl std::error::Error for RoleError {}

/// The boot error of invalid roles (boot check 4): every error, the roles' own in registration
/// order and then the missing `users.manage`. Its message starts with `oxleaf: ` and holds one
/// error per line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RoleErrors(pub Vec<RoleError>);

impl fmt::Display for RoleErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "oxleaf: the roles are invalid:")?;
        for error in &self.0 {
            write!(f, "\n{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for RoleErrors {}

/// The roles an app booted with, in registration order: a singleton of the app's container
/// (`app.resolve::<Roles>()`). Lookups, resolved labels and descriptions, and the leaf actions
/// and capabilities of each role.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Roles {
    roles: Vec<RegisteredRole>,
    /// Every capability registered at boot: the core ones, then the extension ones in
    /// registration order.
    registered: Vec<Capability>,
}

impl Roles {
    /// Every role, in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &RegisteredRole> {
        self.roles.iter()
    }

    /// The role with this handle; `None` for a handle that is not registered (an assignment
    /// whose role is no longer registered grants nothing).
    #[must_use]
    pub fn get(&self, handle: &str) -> Option<&RegisteredRole> {
        self.roles.iter().find(|role| role.handle == handle)
    }

    /// The number of roles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.roles.len()
    }

    /// Whether no role is registered (never true for an app that booted).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roles.is_empty()
    }

    /// Every capability registered at boot, in the order lists of capabilities use: the ten core
    /// ones, then the extension ones in registration order, each as its extension declared it.
    #[must_use]
    pub fn capabilities(&self) -> &[Capability] {
        if self.registered.is_empty() {
            &Capability::ALL
        } else {
            &self.registered
        }
    }
}

/// One role of [`Roles`], as it applies: `view` implied by any leaf action, and the lists in
/// declaration order without repeats.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RegisteredRole {
    handle: String,
    labels: Vec<(String, String)>,
    descriptions: Vec<(String, String)>,
    leaf_actions: Vec<LeafAction>,
    capabilities: Vec<Capability>,
}

impl RegisteredRole {
    /// The handle.
    #[must_use]
    pub fn handle(&self) -> &str {
        &self.handle
    }

    /// The label in an admin language: the declared one, else the English one, else the
    /// humanized handle (`edit-only` gives "Edit only").
    #[must_use]
    pub fn label(&self, language: &str) -> String {
        text_in(&self.labels, language).map_or_else(|| humanize(&self.handle), str::to_owned)
    }

    /// The description in an admin language: the declared one, else the English one, else none.
    #[must_use]
    pub fn description(&self, language: &str) -> Option<&str> {
        text_in(&self.descriptions, language)
    }

    /// The leaf actions the role allows, `view` included when it allows any, in declaration order.
    #[must_use]
    pub fn leaf_actions(&self) -> &[LeafAction] {
        &self.leaf_actions
    }

    /// The capabilities the role holds, in declaration order.
    #[must_use]
    pub fn capabilities(&self) -> &[Capability] {
        &self.capabilities
    }

    /// Whether the role allows the leaf action.
    #[must_use]
    pub fn allows(&self, action: LeafAction) -> bool {
        self.leaf_actions.contains(&action)
    }

    /// Whether the role holds the capability.
    #[must_use]
    pub fn holds(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

/// The text for a language: the language's own, else the English one. A later entry for a
/// language wins over an earlier one.
fn text_in<'a>(texts: &'a [(String, String)], language: &str) -> Option<&'a str> {
    let find = |wanted: &str| {
        texts
            .iter()
            .rev()
            .find(|(declared, _)| declared == wanted)
            .map(|(_, text)| text.as_str())
    };
    find(language).or_else(|| find("en"))
}

/// Boot check 4: the registered roles as they apply, or every error. Reads no table. `extensions`
/// are the capabilities the registered extensions declare, in registration order: a role's
/// extension capabilities and `all_capabilities` resolve against them.
///
/// # Errors
///
/// [`RoleErrors`]: per role in registration order an invalid handle, a duplicate handle, each
/// label or description in another language than `en` or `nl` and each extension capability no
/// registered extension declares; then, when no role holds `users.manage`, that error.
pub(crate) fn validate(
    declared: &[Role],
    extensions: &[ExtensionCapability],
) -> Result<Roles, RoleErrors> {
    let mut errors = Vec::new();
    for (index, role) in declared.iter().enumerate() {
        let handle = role.handle.to_owned();
        if !crate::site::is_type_handle(role.handle) {
            errors.push(RoleError::InvalidHandle {
                role: handle.clone(),
            });
        }
        // Reported once, at the first repeat of a handle.
        let earlier = declared[..index]
            .iter()
            .filter(|other| other.handle == role.handle)
            .count();
        if earlier == 1 {
            errors.push(RoleError::Duplicate {
                role: handle.clone(),
            });
        }
        let mut reported: Vec<&str> = Vec::new();
        for (language, _) in role.labels.iter().chain(&role.descriptions) {
            if !ADMIN_LANGUAGES.contains(language) && !reported.contains(language) {
                reported.push(language);
                errors.push(RoleError::UnknownLanguage {
                    role: handle.clone(),
                    language: (*language).to_owned(),
                });
            }
        }
        let mut unknown: Vec<&str> = Vec::new();
        for capability in &role.capabilities {
            if let Capability::Extension(capability) = capability
                && !extensions.contains(capability)
                && !unknown.contains(&capability.key())
            {
                unknown.push(capability.key());
                errors.push(RoleError::UnknownCapability {
                    role: handle.clone(),
                    key: capability.key().to_owned(),
                });
            }
        }
    }
    if !declared
        .iter()
        .any(|role| role.all || role.capabilities.contains(&Capability::UsersManage))
    {
        errors.push(RoleError::NoUsersManage);
    }
    if !errors.is_empty() {
        return Err(RoleErrors(errors));
    }

    let registered: Vec<Capability> = Capability::ALL
        .into_iter()
        .chain(extensions.iter().copied().map(Capability::Extension))
        .collect();
    let roles = declared
        .iter()
        .map(|role| {
            let implied = !role.actions.is_empty();
            RegisteredRole {
                handle: role.handle.to_owned(),
                labels: owned(&role.labels),
                descriptions: owned(&role.descriptions),
                leaf_actions: LeafAction::ALL
                    .into_iter()
                    .filter(|action| {
                        role.actions.contains(action) || (implied && *action == LeafAction::View)
                    })
                    .collect(),
                capabilities: registered
                    .iter()
                    .copied()
                    .filter(|capability| role.all || role.capabilities.contains(capability))
                    .collect(),
            }
        })
        .collect();
    Ok(Roles { roles, registered })
}

fn owned(texts: &[(&'static str, &'static str)]) -> Vec<(String, String)> {
    texts
        .iter()
        .map(|(language, text)| ((*language).to_owned(), (*text).to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Capability::{AssetsView, RedirectsView, UsersManage};
    use LeafAction::{Edit, Move, Translate, View};

    fn manager() -> Role {
        Role::new("manager").capabilities([UsersManage])
    }

    #[test]
    fn the_wire_forms_round_trip_in_the_order_of_12_1() {
        let actions: Vec<&str> = LeafAction::ALL.iter().map(|a| a.as_str()).collect();
        assert_eq!(
            actions,
            ["view", "edit", "translate", "publish", "delete", "move"]
        );
        let capabilities: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(
            capabilities,
            [
                "redirects.view",
                "redirects.manage",
                "assets.view",
                "assets.upload",
                "assets.edit",
                "assets.delete",
                "users.manage",
                "audit.view",
                "tokens.manage_all",
                "trash.empty",
            ]
        );
        for action in LeafAction::ALL {
            let json = serde_json::to_value(action).expect("serializable");
            assert_eq!(json, serde_json::json!(action.as_str()));
            assert_eq!(
                serde_json::from_value::<LeafAction>(json).expect("readable"),
                action
            );
            assert_eq!(action.as_str().parse::<LeafAction>(), Ok(action));
        }
        for capability in Capability::ALL {
            let json = serde_json::to_value(capability).expect("serializable");
            assert_eq!(json, serde_json::json!(capability.as_str()));
            assert_eq!(
                serde_json::from_value::<Capability>(json).expect("readable"),
                capability
            );
            assert_eq!(capability.as_str().parse::<Capability>(), Ok(capability));
        }
        assert!("View".parse::<LeafAction>().is_err());
        assert!("users_manage".parse::<Capability>().is_err());
        let scoped: Vec<Capability> = Capability::ALL
            .into_iter()
            .filter(|c| c.is_scoped())
            .collect();
        assert_eq!(
            scoped,
            [Capability::RedirectsView, Capability::RedirectsManage]
        );
    }

    #[test]
    fn any_leaf_action_implies_view_and_lists_follow_12_1() {
        let roles = validate(
            &[
                manager(),
                Role::new("edit-only").allow([Edit]),
                Role::new("mixed").allow([Move, Edit, Move]).capabilities([
                    UsersManage,
                    RedirectsView,
                    AssetsView,
                    RedirectsView,
                ]),
                Role::new("nothing"),
            ],
            &[],
        )
        .expect("valid roles");

        assert_eq!(roles.get("edit-only").unwrap().leaf_actions(), [View, Edit]);
        let mixed = roles.get("mixed").unwrap();
        assert_eq!(mixed.leaf_actions(), [View, Edit, Move]);
        assert_eq!(
            mixed.capabilities(),
            [RedirectsView, AssetsView, UsersManage]
        );
        assert!(mixed.allows(View) && mixed.allows(Move) && !mixed.allows(Translate));
        assert!(mixed.holds(UsersManage) && !mixed.holds(Capability::TrashEmpty));
        assert!(roles.get("nothing").unwrap().leaf_actions().is_empty());
        assert!(roles.get("no-such-role").is_none());
        let handles: Vec<&str> = roles.iter().map(RegisteredRole::handle).collect();
        assert_eq!(handles, ["manager", "edit-only", "mixed", "nothing"]);
    }

    #[test]
    fn labels_fall_back_to_english_then_to_the_humanized_handle() {
        let roles = validate(
            &[
                manager().label("en", "Manager").label("nl", "Beheerder"),
                Role::new("edit-only").description("en", "Edits"),
                Role::new("renamed")
                    .label("en", "First")
                    .label("en", "Second"),
            ],
            &[],
        )
        .expect("valid roles");

        let manager = roles.get("manager").unwrap();
        assert_eq!(manager.label("en"), "Manager");
        assert_eq!(manager.label("nl"), "Beheerder");
        assert_eq!(manager.description("nl"), None);
        let edit_only = roles.get("edit-only").unwrap();
        assert_eq!(edit_only.label("en"), "Edit only");
        assert_eq!(edit_only.label("nl"), "Edit only");
        assert_eq!(edit_only.description("nl"), Some("Edits"));
        assert_eq!(roles.get("renamed").unwrap().label("nl"), "Second");
    }

    #[test]
    fn every_role_error_is_reported_in_registration_order() {
        let errors = validate(
            &[
                Role::new("Manager").label("de", "Leiter"),
                Role::new("twin"),
                Role::new("twin").description("fr", "x").label("fr", "y"),
                Role::new("twin"),
            ],
            &[],
        )
        .expect_err("invalid roles");

        assert_eq!(
            errors.0,
            [
                RoleError::InvalidHandle {
                    role: "Manager".to_owned()
                },
                RoleError::UnknownLanguage {
                    role: "Manager".to_owned(),
                    language: "de".to_owned()
                },
                RoleError::Duplicate {
                    role: "twin".to_owned()
                },
                RoleError::UnknownLanguage {
                    role: "twin".to_owned(),
                    language: "fr".to_owned()
                },
                RoleError::NoUsersManage,
            ]
        );
        let message = errors.to_string();
        let lines: Vec<&str> = message.lines().collect();
        assert_eq!(lines[0], "oxleaf: the roles are invalid:");
        assert_eq!(lines.len(), 6, "{message}");
        assert!(lines[1].contains("invalid role handle") && lines[1].contains("Manager"));
        assert!(lines[2].contains("unknown admin language") && lines[2].contains("Manager"));
        assert!(lines[3].contains("duplicate role") && lines[3].contains("twin"));
        assert!(lines[5].contains("no role holds users.manage"));
    }

    #[test]
    fn no_roles_at_all_is_the_missing_users_manage() {
        assert_eq!(
            validate(&[], &[]).expect_err("no roles").0,
            [RoleError::NoUsersManage]
        );
    }

    #[test]
    fn the_defaults_are_the_five_roles_of_admin_ux_4_7() {
        let roles = validate(&Role::defaults(), &[]).expect("valid roles");
        let summary: Vec<(String, String, Vec<&str>, Vec<&str>)> = roles
            .iter()
            .map(|role| {
                (
                    role.handle().to_owned(),
                    role.label("en"),
                    role.leaf_actions().iter().map(|a| a.as_str()).collect(),
                    role.capabilities().iter().map(|c| c.as_str()).collect(),
                )
            })
            .collect();
        let assets = ["assets.view", "assets.upload", "assets.edit"];
        assert_eq!(
            summary,
            [
                (
                    "administrator".to_owned(),
                    "Administrator".to_owned(),
                    vec!["view", "edit", "publish", "delete", "move"],
                    Capability::ALL.iter().map(|c| c.as_str()).collect(),
                ),
                (
                    "publisher".to_owned(),
                    "Publisher".to_owned(),
                    vec!["view", "edit", "publish", "delete", "move"],
                    vec![
                        "redirects.view",
                        "redirects.manage",
                        assets[0],
                        assets[1],
                        assets[2],
                        "assets.delete",
                    ],
                ),
                (
                    "editor".to_owned(),
                    "Editor".to_owned(),
                    vec!["view", "edit"],
                    vec!["redirects.view", assets[0], assets[1], assets[2]],
                ),
                (
                    "translator".to_owned(),
                    "Translator".to_owned(),
                    vec!["view", "translate"],
                    vec!["assets.view", "assets.edit"],
                ),
                (
                    "viewer".to_owned(),
                    "Viewer".to_owned(),
                    vec!["view"],
                    vec!["assets.view"],
                ),
            ]
        );
    }

    #[test]
    fn the_test_admin_holds_everything() {
        let roles = validate(&[Role::test_admin()], &[]).expect("valid roles");
        let admin = roles.get("admin").unwrap();
        assert_eq!(admin.leaf_actions(), LeafAction::ALL);
        assert_eq!(admin.capabilities(), Capability::ALL);
    }
}

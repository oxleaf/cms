//! Roles in code (docs/spec/editorial-access.md 12.1): the leaf actions, the capabilities, the
//! `Role` a site registers with `ox.role(…)`, boot check 4 and the registry of the roles an app
//! booted with.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::schema::humanize;

/// The languages a role's label and description may name: the admin languages.
pub(crate) const ADMIN_LANGUAGES: [&str; 2] = ["en", "nl"];

/// What a principal may do with a leaf on a site (12.1). The wire form is the lower-case name;
/// the order of the variants is the order lists of leaf actions use.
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
    View,
    Edit,
    Translate,
    Publish,
    Delete,
    Move,
}

impl LeafAction {
    /// Every leaf action, in the order of 12.1.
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

/// A permission that is not a leaf action (12.1, 12.7). A scoped capability is held on the sites
/// an assignment covers; an install-wide one is held through any assignment. The order of the
/// variants is the order of 12.1, which lists of capabilities use.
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
pub enum Capability {
    /// `redirects.view`, scoped.
    #[serde(rename = "redirects.view")]
    RedirectsView,
    /// `redirects.manage`, scoped.
    #[serde(rename = "redirects.manage")]
    RedirectsManage,
    /// `assets.view`, install-wide.
    #[serde(rename = "assets.view")]
    AssetsView,
    /// `assets.upload`, install-wide.
    #[serde(rename = "assets.upload")]
    AssetsUpload,
    /// `assets.edit`, install-wide.
    #[serde(rename = "assets.edit")]
    AssetsEdit,
    /// `assets.delete`, install-wide.
    #[serde(rename = "assets.delete")]
    AssetsDelete,
    /// `users.manage`, install-wide.
    #[serde(rename = "users.manage")]
    UsersManage,
    /// `audit.view`, install-wide.
    #[serde(rename = "audit.view")]
    AuditView,
    /// `tokens.manage_all`, install-wide.
    #[serde(rename = "tokens.manage_all")]
    TokensManageAll,
    /// `trash.empty`, install-wide; a user actor only (12.7).
    #[serde(rename = "trash.empty")]
    TrashEmpty,
}

impl Capability {
    /// Every capability, in the order of 12.1.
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

    /// The wire form, such as `users.manage`.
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
        }
    }

    /// Whether the capability is held per site (`redirects.*`); the others are install-wide.
    #[must_use]
    pub const fn is_scoped(self) -> bool {
        matches!(
            self,
            Capability::RedirectsView | Capability::RedirectsManage
        )
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = UnknownWireForm;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Capability::ALL
            .into_iter()
            .find(|capability| capability.as_str() == text)
            .ok_or_else(|| UnknownWireForm(text.to_owned()))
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
/// boot (12.1). Registered with `ox.role(role)`; roles keep their registration order.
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

    /// The five roles of docs/spec/admin-ux.md 4.7, in this order: administrator, publisher,
    /// editor, translator, viewer.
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
                .capabilities(Capability::ALL),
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

    /// The default role `admin` of the test schemas (docs/spec/content-model.md 13): every leaf
    /// action and every capability.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn test_admin() -> Role {
        Role::new("admin")
            .allow(LeafAction::ALL)
            .capabilities(Capability::ALL)
    }
}

/// One error of boot check 4 (12.1). Each names the role it is about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RoleError {
    /// The handle is not a type handle.
    InvalidHandle { role: String },
    /// A second role with a handle already registered.
    Duplicate { role: String },
    /// A label or description names a language other than `en` or `nl`.
    UnknownLanguage { role: String, language: String },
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
            RoleError::NoUsersManage => f.write_str(
                "no role holds users.manage: register a role with Capability::UsersManage",
            ),
        }
    }
}

impl std::error::Error for RoleError {}

/// The boot error of invalid roles (boot check 4 of docs/spec/starter-hosting.md 3.2): every
/// error, the roles' own in registration order and then the missing `users.manage`. Its message
/// starts with `oxleaf: ` and holds one error per line.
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
}

/// One role of [`Roles`], as it applies: `view` implied by any leaf action, and the lists in the
/// order of 12.1 without repeats.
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

    /// The leaf actions the role allows, `view` included when it allows any, in the order of
    /// 12.1.
    #[must_use]
    pub fn leaf_actions(&self) -> &[LeafAction] {
        &self.leaf_actions
    }

    /// The capabilities the role holds, in the order of 12.1.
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

/// Boot check 4 (12.1): the registered roles as they apply, or every error. Reads no table.
///
/// # Errors
///
/// [`RoleErrors`]: per role in registration order an invalid handle, a duplicate handle and each
/// label or description in another language than `en` or `nl`; then, when no role holds
/// `users.manage`, that error.
pub(crate) fn validate(declared: &[Role]) -> Result<Roles, RoleErrors> {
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
    }
    if !declared
        .iter()
        .any(|role| role.capabilities.contains(&Capability::UsersManage))
    {
        errors.push(RoleError::NoUsersManage);
    }
    if !errors.is_empty() {
        return Err(RoleErrors(errors));
    }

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
                capabilities: Capability::ALL
                    .into_iter()
                    .filter(|capability| role.capabilities.contains(capability))
                    .collect(),
            }
        })
        .collect();
    Ok(Roles { roles })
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
        let roles = validate(&[
            manager(),
            Role::new("edit-only").allow([Edit]),
            Role::new("mixed").allow([Move, Edit, Move]).capabilities([
                UsersManage,
                RedirectsView,
                AssetsView,
                RedirectsView,
            ]),
            Role::new("nothing"),
        ])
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
        let roles = validate(&[
            manager().label("en", "Manager").label("nl", "Beheerder"),
            Role::new("edit-only").description("en", "Edits"),
            Role::new("renamed")
                .label("en", "First")
                .label("en", "Second"),
        ])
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
        let errors = validate(&[
            Role::new("Manager").label("de", "Leiter"),
            Role::new("twin"),
            Role::new("twin").description("fr", "x").label("fr", "y"),
            Role::new("twin"),
        ])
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
            validate(&[]).expect_err("no roles").0,
            [RoleError::NoUsersManage]
        );
    }

    #[test]
    fn the_defaults_are_the_five_roles_of_admin_ux_4_7() {
        let roles = validate(&Role::defaults()).expect("valid roles");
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
        let roles = validate(&[Role::test_admin()]).expect("valid roles");
        let admin = roles.get("admin").unwrap();
        assert_eq!(admin.leaf_actions(), LeafAction::ALL);
        assert_eq!(admin.capabilities(), Capability::ALL);
    }
}

//! Role assignments: a role on a scope, limited to panels or not.

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::id::AssignmentId;

/// Where an assignment applies: a whole site group, or one site.
///
/// JSON: `{ "site_group": "demo" }` or `{ "site": "demo-nl" }`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Every site of the site group with this handle; JSON `{ "site_group": "<handle>" }`.
    SiteGroup(String),
    /// The one site with this handle; JSON `{ "site": "<handle>" }`.
    Site(String),
}

/// Which panels an assignment's leaf actions are limited to: every panel, or the named panels of
/// the scope's site group. It restricts the leaf actions of the assignment and nothing else.
///
/// JSON: `"all"` or `["news", "pages"]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PanelLimit {
    /// Every panel; JSON `"all"`.
    All,
    /// Only the panels with these handles; JSON `["news", "pages"]`.
    Only(Vec<String>),
}

/// One stored assignment of a user: its identifier, the role handle, the scope and the panel
/// limit. JSON: `{ "id", "role", "scope", "panels" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RoleAssignment {
    /// The assignment's identifier.
    pub id: AssignmentId,
    /// The handle of the assigned role.
    pub role: String,
    /// Where the assignment applies.
    pub scope: Scope,
    /// The panels the assignment's leaf actions are limited to.
    pub panels: PanelLimit,
}

/// An assignment as an input names it: a role handle, a scope and a panel limit. JSON: `{ "role",
/// "scope", "panels" }`; other keys are refused, as in every input.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssignmentInput {
    /// The handle of the role to assign.
    pub role: String,
    /// Where the assignment applies.
    pub scope: Scope,
    /// The panels the assignment's leaf actions are limited to.
    pub panels: PanelLimit,
}

impl AssignmentInput {
    /// Whether two assignments are equal in role, scope and panels (equal ones are stored once),
    /// whatever the order of the panels and however often one is named.
    pub(crate) fn same_as(&self, other: &AssignmentInput) -> bool {
        fn panels(limit: &PanelLimit) -> Option<std::collections::BTreeSet<&str>> {
            match limit {
                PanelLimit::All => None,
                PanelLimit::Only(panels) => Some(panels.iter().map(String::as_str).collect()),
            }
        }
        self.role == other.role
            && self.scope == other.scope
            && panels(&self.panels) == panels(&other.panels)
    }
}

impl Serialize for PanelLimit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            PanelLimit::All => serializer.serialize_str("all"),
            PanelLimit::Only(panels) => panels.serialize(serializer),
        }
    }
}

/// `"all"` or an array of panel handles, inline.
impl schemars::JsonSchema for PanelLimit {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PanelLimit".into()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        "oxleaf::auth::PanelLimit".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "type": "string", "const": "all" },
                { "type": "array", "items": { "type": "string" } }
            ]
        })
    }
}

impl<'de> Deserialize<'de> for PanelLimit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<PanelLimit, D::Error> {
        struct LimitVisitor;

        impl<'de> Visitor<'de> for LimitVisitor {
            type Value = PanelLimit;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(r#""all" or an array of panel handles"#)
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<PanelLimit, E> {
                if text == "all" {
                    Ok(PanelLimit::All)
                } else {
                    Err(E::invalid_value(de::Unexpected::Str(text), &self))
                }
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<PanelLimit, A::Error> {
                let mut panels = Vec::new();
                while let Some(panel) = seq.next_element::<String>()? {
                    panels.push(panel);
                }
                Ok(PanelLimit::Only(panels))
            }
        }

        deserializer.deserialize_any(LimitVisitor)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn scopes_and_panel_limits_have_the_json_forms_of_12_2() {
        let forms = [
            (
                AssignmentInput {
                    role: "editor".to_owned(),
                    scope: Scope::SiteGroup("demo".to_owned()),
                    panels: PanelLimit::All,
                },
                json!({ "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }),
            ),
            (
                AssignmentInput {
                    role: "translator".to_owned(),
                    scope: Scope::Site("demo-nl".to_owned()),
                    panels: PanelLimit::Only(vec!["news".to_owned(), "pages".to_owned()]),
                },
                json!({ "role": "translator", "scope": { "site": "demo-nl" }, "panels": ["news", "pages"] }),
            ),
        ];

        for (input, form) in forms {
            assert_eq!(serde_json::to_value(&input).expect("serializes"), form);
            assert_eq!(
                serde_json::from_value::<AssignmentInput>(form).expect("reads"),
                input
            );
        }
        assert_eq!(
            serde_json::from_value::<PanelLimit>(json!([])).expect("reads"),
            PanelLimit::Only(Vec::new())
        );
        assert!(serde_json::from_value::<PanelLimit>(json!("some")).is_err());
        assert!(serde_json::from_value::<Scope>(json!({ "group": "demo" })).is_err());
    }

    #[test]
    fn a_stored_assignment_carries_its_identifier() {
        let id: AssignmentId = "5e1a0000-0000-4000-8000-000000000002"
            .parse()
            .expect("an id");
        let assignment = RoleAssignment {
            id,
            role: "editor".to_owned(),
            scope: Scope::SiteGroup("demo".to_owned()),
            panels: PanelLimit::Only(vec!["news".to_owned()]),
        };

        assert_eq!(
            serde_json::to_value(&assignment).expect("serializes"),
            json!({ "id": id.to_string(), "role": "editor", "scope": { "site_group": "demo" }, "panels": ["news"] })
        );
    }
}

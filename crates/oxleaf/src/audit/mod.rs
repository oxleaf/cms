//! The audit log (docs/spec/editorial-access.md).
//!
//! The storage slice brings only the shared type [`ActorRef`] (editorial-access.md 2.4): how a
//! record names its actor. The audit log itself arrives with the slice that owns it.

use serde::{Deserialize, Serialize};

use crate::id::{TokenId, UserId};

/// Who acted: the actor kinds of docs/spec/architecture.md 5.6. The wire form is lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActorKind {
    User,
    Token,
    System,
}

/// How every record names its actor: revisions, audit entries, trash items, stale-version
/// answers and presence. Names are stored with the record, so a record stays readable after a
/// token is revoked or a user is renamed.
///
/// The JSON form (docs/spec/architecture.md 5.15) leaves out the members that are `None`:
/// `{ "kind": "user", "user": id, "name": "…" }`,
/// `{ "kind": "token", "token": id, "user": owner id, "name": "…", "token_name": "…" }` or
/// `{ "kind": "system" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorRef {
    /// `user`, `token` or `system`.
    pub kind: ActorKind,
    /// The user; for a token, its owner; `None` for the system actor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserId>,
    /// The user's name when the record was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Only for kind `token`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<TokenId>,
    /// The token's name when the record was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_name: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_json_form_leaves_out_what_is_not_known() {
        let user: UserId = "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("an id");
        let token: TokenId = "5e1a0000-0000-4000-8000-000000000002"
            .parse()
            .expect("an id");

        let person = ActorRef {
            kind: ActorKind::User,
            user: Some(user),
            name: Some("Eddie Editor".to_owned()),
            token: None,
            token_name: None,
        };
        assert_eq!(
            serde_json::to_value(&person).expect("serializes"),
            json!({ "kind": "user", "user": user.to_string(), "name": "Eddie Editor" })
        );

        let agent = ActorRef {
            kind: ActorKind::Token,
            user: Some(user),
            name: Some("Paula Publisher".to_owned()),
            token: Some(token),
            token_name: Some("Content agent".to_owned()),
        };
        let json = serde_json::to_value(&agent).expect("serializes");
        assert_eq!(
            json,
            json!({
                "kind": "token",
                "user": user.to_string(),
                "name": "Paula Publisher",
                "token": token.to_string(),
                "token_name": "Content agent"
            })
        );
        assert_eq!(
            serde_json::from_value::<ActorRef>(json).expect("reads"),
            agent
        );

        let system = ActorRef {
            kind: ActorKind::System,
            user: None,
            name: None,
            token: None,
            token_name: None,
        };
        assert_eq!(
            serde_json::to_value(&system).expect("serializes"),
            json!({ "kind": "system" })
        );
    }
}

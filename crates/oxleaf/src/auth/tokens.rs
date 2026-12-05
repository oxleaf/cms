//! The token actions (docs/spec/editorial-access.md 13.4, docs/spec/actions.md 6.9):
//! `CreateToken` and `RevokeToken`.
//!
//! Both are for users only: an agent token is refused before anything else (actions.md 2.3 rule
//! 2), so an agent can never mint or revoke credentials (TC-EDITORIAL-12), and the `system`
//! actor, which owns no tokens, gets `PermissionDenied` too.
//!
//! `CreateToken` follows the order of errors of actions.md 4.4 (the slice plan's decision 2):
//! `InvalidInput` when the input decodes (an `expires_in_days` other than 7, 30, 90 or 365), the
//! user-only check, the `system` actor, `InvalidInput` for a site handle that is not registered or
//! an action other than `view`, `edit`, `publish` and `delete` (13.4 step 2), `PermissionDenied`
//! with the permission and the site for scopes the owner does not hold under any assignment
//! (step 5, a panel-limited one counts), then `ValidationFailed` for the form rules (step 3). It
//! stores the token with `view` added to every site that has another action (step 4); its output
//! is the only place the secret ever appears.

use std::collections::BTreeMap;
use std::fmt;

use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::account::acting_user;
use super::read::wire_time;
use super::token::{
    self as store, TokenRecord, check_scopes, form_failed, form_problems, with_view,
};
use super::{AccessSummary, Capability, LeafAction};
use crate::action::events;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, Error, ErrorData, ErrorKind,
    EventMeta, Outcome, Permission, time_text,
};
use crate::audit::TargetKind;
use crate::id::TokenId;

/// The lifetimes a token may get, in days (13.4 step 2, actions.md 6.9).
const EXPIRY_DAYS: [u16; 4] = [7, 30, 90, 365];

/// Their text forms, for the decoder's `unknown variant` message (code `enum`, actions.md 5.2).
const EXPIRY_DAYS_TEXT: &[&str] = &["7", "30", "90", "365"];

/// The lifetime of a token when `expires_in_days` is left out.
const DEFAULT_EXPIRY_DAYS: u16 = 30;

/// The seconds of a day: `expires_at` is now plus `expires_in_days` times this (13.4 step 6).
const DAY_SECONDS: i64 = 86_400;

/// What `CreateToken` needs to be listed (actions.md 6.11): every user actor has it.
const SELF_SERVICE: &[Permission] = &[Permission::SelfService];

/// What `RevokeToken` needs to be listed (actions.md 6.11).
const REVOKE_NEEDS: &[Permission] = &[
    Permission::SelfService,
    Permission::Capability(Capability::TokensManageAll),
];

// --- Inputs --------------------------------------------------------------------------------------

/// Creates an agent token for the acting user (editorial-access.md 13.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateToken {
    /// The token's name: 1 to 80 characters after trimming, unique among the user's tokens.
    pub name: String,
    /// The token's lifetime in days: 7, 30, 90 or 365.
    #[serde(
        default = "default_expires_in_days",
        deserialize_with = "expires_in_days"
    )]
    #[schemars(schema_with = "expires_in_days_schema")]
    pub expires_in_days: Option<u16>,
    /// Site handle to the leaf actions the token may do there: view, edit, publish and delete,
    /// each one the user holds on that site. view is added to every site with another action.
    /// At least one site needs at least one action.
    #[schemars(schema_with = "scopes_schema")]
    pub scopes: BTreeMap<String, Vec<LeafAction>>,
}

/// Deletes an agent token (editorial-access.md 13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokeToken {
    /// The token to revoke.
    pub token: TokenId,
}

/// `expires_in_days` when it is left out: 30 (actions.md 6.9), which the schema shows as its
/// `default`.
#[allow(
    clippy::unnecessary_wraps,
    reason = "serde's `default` of an `Option` field returns the `Option`"
)]
fn default_expires_in_days() -> Option<u16> {
    Some(DEFAULT_EXPIRY_DAYS)
}

/// `expires_in_days` when it is given: one of 7, 30, 90 and 365; any other integer is a value
/// outside the enumeration (`InvalidInput`, code `enum`).
fn expires_in_days<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u16>, D::Error> {
    let days = i64::deserialize(deserializer)?;
    match u16::try_from(days)
        .ok()
        .filter(|days| EXPIRY_DAYS.contains(days))
    {
        Some(days) => Ok(Some(days)),
        None => Err(serde::de::Error::unknown_variant(
            &days.to_string(),
            EXPIRY_DAYS_TEXT,
        )),
    }
}

/// The schema of `expires_in_days`: an enumeration (actions.md 6.9); its `default` comes from
/// the serde default.
fn expires_in_days_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "integer",
        "enum": EXPIRY_DAYS,
    })
}

/// The schema of `scopes`: an object of site handle to a list of the four leaf actions a token
/// may hold (actions.md 6.1 `TokenScopes`).
fn scopes_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "additionalProperties": {
            "type": "array",
            "items": { "enum": ["view", "edit", "publish", "delete"] },
        },
    })
}

// --- Outputs -------------------------------------------------------------------------------------

/// The output of `CreateToken` (13.4): the new token and its secret, `oxl_` followed by 43
/// characters of base64url. This output is the only place the secret ever appears, so its
/// `Debug` form leaves the secret out. A type of its own, apart from the event
/// `oxleaf::action::events::TokenCreated` of the same name.
#[derive(Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TokenCreated {
    pub token: TokenId,
    pub secret: String,
    pub name: String,
    /// As stored: `view` with every other action.
    pub scopes: BTreeMap<String, Vec<LeafAction>>,
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub created_at: Timestamp,
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub expires_at: Timestamp,
}

impl fmt::Debug for TokenCreated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenCreated")
            .field("token", &self.token)
            .field("name", &self.name)
            .field("scopes", &self.scopes)
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The output of `RevokeToken`: the token the action deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TokenResult {
    pub token: TokenId,
}

// --- CreateToken ---------------------------------------------------------------------------------

impl Action for CreateToken {
    type Output = TokenCreated;
    const META: ActionMeta = ActionMeta {
        name: "CreateToken",
        wire_name: "token_create",
        audit_code: "token_created",
        event: "TokenCreated",
        title: "Create an agent token",
        description: "Creates an agent token for the acting user, with scopes that the user holds \
                      and a lifetime of 7, 30, 90 or 365 days. The output carries the token's \
                      secret, the only time it is ever shown. A user actor only.",
        needs: SELF_SERVICE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        // The typed path skips decoding, which refuses another lifetime on the dynamic path.
        lifetime(self.expires_in_days)?;
        acting_user::<Self>(cx)?;
        check_scopes(&self.scopes, cx.sites())?;
        // What the owner holds under any assignment, a panel-limited one included (13.4 step 5).
        let held = cx.access().summary(cx.principal()).await;
        match first_not_held(&with_view(&self.scopes), &held) {
            None => Ok(()),
            Some((site, action)) => Err(Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "The acting user does not hold {action} on the site {site}, so a token of \
                     theirs cannot have it."
                ),
                ErrorData::PermissionDenied {
                    permission: Some(action.as_str().to_owned()),
                    site: Some(site.to_owned()),
                    reason: None,
                },
            )),
        }
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let owner = acting_user::<Self>(cx)?;
        let problems = form_problems(cx.tx(), owner, self.name.trim(), &self.scopes).await?;
        if problems.is_empty() {
            Ok(())
        } else {
            Err(form_failed(problems))
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<TokenCreated>, Error> {
        let owner = acting_user::<Self>(cx)?;
        let days = lifetime(self.expires_in_days)?;
        let now = crate::clock::truncate_to_millis(cx.now());
        let expires_at = now + SignedDuration::from_secs(i64::from(days) * DAY_SECONDS);
        let secret = store::new_secret()?;
        let record = TokenRecord {
            id: TokenId::new(),
            owner,
            name: self.name.trim().to_owned(),
            scopes: with_view(&self.scopes),
            created_at: now,
            expires_at,
            last_used_at: None,
        };
        store::insert(cx.tx(), &record, &secret.hash).await?;
        let audit = token_audit(
            record.id,
            &record.name,
            json!({ "scopes": record.scopes, "expires_at": time_text(expires_at) }),
        );
        let event = events::TokenCreated {
            meta: meta::<Self>(cx),
            token: record.id,
            user: owner,
        };
        Ok(Outcome::changed(
            TokenCreated {
                token: record.id,
                secret: secret.token,
                name: record.name,
                scopes: record.scopes,
                created_at: record.created_at,
                expires_at: record.expires_at,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

/// The lifetime in days: the given one, which must be 7, 30, 90 or 365, else 30.
fn lifetime(days: Option<u16>) -> Result<u16, Error> {
    match days {
        None => Ok(DEFAULT_EXPIRY_DAYS),
        Some(days) if EXPIRY_DAYS.contains(&days) => Ok(days),
        Some(days) => Err(Error::invalid_input(
            "/expires_in_days",
            "enum",
            format!("A token lives 7, 30, 90 or 365 days, not {days}."),
        )),
    }
}

/// The first site and leaf action of the scopes, in site order and then in the order of 12.1,
/// that the owner, whose access `held` is, does not hold on that site.
fn first_not_held<'s>(
    scopes: &'s BTreeMap<String, Vec<LeafAction>>,
    held: &AccessSummary,
) -> Option<(&'s str, LeafAction)> {
    scopes.iter().find_map(|(site, actions)| {
        let on_site = held.sites.iter().find(|access| access.site == *site);
        actions
            .iter()
            .find(|action| !on_site.is_some_and(|access| access.leaf_actions.contains(action)))
            .map(|action| (site.as_str(), *action))
    })
}

// --- RevokeToken ---------------------------------------------------------------------------------

impl Action for RevokeToken {
    type Output = TokenResult;
    const META: ActionMeta = ActionMeta {
        name: "RevokeToken",
        wire_name: "token_revoke",
        audit_code: "token_revoked",
        event: "TokenRevoked",
        title: "Revoke an agent token",
        description: "Deletes an agent token; every request with it is refused from then on. \
                      The token's owner, or a user who holds tokens.manage_all. A user actor \
                      only.",
        needs: REVOKE_NEEDS,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let actor = acting_user::<Self>(cx)?;
        // Whether the actor may revoke depends on the token's owner, so the token comes first
        // (actions.md 4.4 items 5 and 6).
        let token = stored(cx, self.token).await?;
        if token.owner != actor {
            cx.access()
                .capability(cx.principal(), Capability::TokensManageAll, None)
                .await?;
        }
        Ok(())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<TokenResult>, Error> {
        let token = stored(cx, self.token).await?;
        if !store::delete(cx.tx(), token.id).await? {
            return Err(Error::not_found("token", token.id.to_string()));
        }
        let event = events::TokenRevoked {
            meta: meta::<Self>(cx),
            token: token.id,
            user: token.owner,
        };
        Ok(Outcome::changed(
            TokenResult { token: token.id },
            token_audit(token.id, &token.name, json!({ "owner": token.owner })),
            vec![Box::new(event)],
        ))
    }
}

/// The stored token, read through the action's transaction.
///
/// # Errors
///
/// `NotFound` with the resource `token` for an unknown token (a revoked one included).
async fn stored(cx: &mut ActionCx<'_>, token: TokenId) -> Result<TokenRecord, Error> {
    store::get_in(&mut cx.tx().framework(), token)
        .await?
        .ok_or_else(|| Error::not_found("token", token.to_string()))
}

/// The audit draft of a token action: the token as target, labelled with its name; no site.
fn token_audit(token: TokenId, name: &str, details: Value) -> AuditDraft {
    AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::Token,
            id: Some(token.as_uuid()),
            label: name.to_owned(),
        }),
        site: None,
        site_group: None,
        details,
    }
}

fn meta<A: Action>(cx: &ActionCx<'_>) -> EventMeta {
    EventMeta::new(A::META.name, cx.principal(), cx.now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::SiteAccess;

    fn decoded(input: Value) -> Result<CreateToken, String> {
        serde_json::from_value(input).map_err(|error| error.to_string())
    }

    #[test]
    fn expires_in_days_is_one_of_four_lifetimes_and_may_be_left_out() {
        let scopes = json!({ "demo-en": ["view"] });

        for days in EXPIRY_DAYS {
            let input = decoded(json!({ "name": "t", "expires_in_days": days, "scopes": scopes }))
                .expect("a lifetime of the enumeration");
            assert_eq!(input.expires_in_days, Some(days));
            assert_eq!(lifetime(input.expires_in_days), Ok(days));
        }
        let default = decoded(json!({ "name": "t", "scopes": scopes })).expect("left out");
        assert_eq!(default.expires_in_days, Some(30));
        assert_eq!(lifetime(None), Ok(30));
        for days in [json!(60), json!(0), json!(-7), json!(70_000)] {
            let error = decoded(json!({ "name": "t", "expires_in_days": days, "scopes": scopes }))
                .expect_err("outside the enumeration");
            assert!(error.starts_with("unknown variant"), "{days}: {error}");
        }
        assert!(
            decoded(json!({ "name": "t", "expires_in_days": "30", "scopes": scopes }))
                .expect_err("a string")
                .starts_with("invalid type")
        );
        assert!(lifetime(Some(60)).is_err());
    }

    #[test]
    fn the_inputs_reject_unknown_keys_and_empty_scopes_still_decode() {
        assert!(decoded(json!({ "name": "t", "scopes": {}, "secret": "x" })).is_err());
        assert_eq!(
            decoded(json!({ "name": "t", "scopes": {} }))
                .expect("{} reaches validation")
                .scopes,
            BTreeMap::new()
        );
        assert!(serde_json::from_value::<RevokeToken>(json!({ "token": "x" })).is_err());
    }

    #[test]
    fn the_debug_form_of_token_created_leaves_the_secret_out() {
        let created = TokenCreated {
            token: TokenId::new(),
            secret: "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA".to_owned(),
            name: "Bot".to_owned(),
            scopes: BTreeMap::new(),
            created_at: Timestamp::UNIX_EPOCH,
            expires_at: Timestamp::UNIX_EPOCH,
        };

        let debug = format!("{created:?}");
        assert!(!debug.contains("oxl_"), "{debug}");
        assert!(debug.contains("Bot"), "{debug}");
    }

    #[test]
    fn the_first_scope_not_held_is_named_in_site_and_action_order() {
        let held = AccessSummary {
            sites: vec![SiteAccess {
                site: "demo-en".to_owned(),
                site_group: "demo".to_owned(),
                leaf_actions: vec![LeafAction::View, LeafAction::Edit],
                capabilities: Vec::new(),
                panels: Vec::new(),
            }],
            capabilities: Vec::new(),
        };
        let scopes = |value: Value| -> BTreeMap<String, Vec<LeafAction>> {
            with_view(&serde_json::from_value(value).expect("scopes"))
        };

        assert_eq!(
            first_not_held(&scopes(json!({ "demo-en": ["edit"] })), &held),
            None
        );
        assert_eq!(
            first_not_held(&scopes(json!({ "demo-en": ["delete", "publish"] })), &held),
            Some(("demo-en", LeafAction::Publish))
        );
        assert_eq!(
            first_not_held(
                &scopes(json!({ "demo-nl": ["view"], "demo-en": ["view"] })),
                &held
            ),
            Some(("demo-nl", LeafAction::View))
        );
    }
}

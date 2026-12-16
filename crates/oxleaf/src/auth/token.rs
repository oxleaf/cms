//! Agent tokens: the token store, token authentication and the read `token_list`.
//!
//! A token belongs to one user, its owner, and lets an agent or a script act through MCP and the
//! CLI with a subset of the owner's permissions. Its secret is `oxl_` followed by 43 characters of
//! unpadded base64url (32 random bytes). The secret is handed out once and stored only as the
//! lowercase hex SHA-256 of the whole secret; it never appears in a list, an audit entry, an event,
//! the write log or a log line, and no `Debug` form of this module shows it.
//!
//! - [`authenticate_token`] resolves a secret to its [`TokenIdentity`]. Like
//!   `oxleaf::auth::sign_in` it gets the app's storage from the app context.
//! - [`TokenList`] is the read `token_list`.
//! - `oxleaf::auth::provision::token` creates a token without an acting user, through the form
//!   rules of this module; the actions `CreateToken` and `RevokeToken` use the same rules and the
//!   same store.
//!
//! The table `oxleaf_tokens` is read and written only here (and created by its migration). Its
//! column `seq`, the insertion order, breaks the tie of the newest-first order when two tokens
//! share `created_at`.

use std::collections::{BTreeMap, HashSet};

use laravel::db::{Builder, FromRow, Row, Value, col, values};
use laravel::model::Model;
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::read::{opt_wire_time, wire_time};
use super::store::{self as users, UserRecord};
use super::{AccessSummary, Capability, LeafAction, UserStatus, models, secret};
use crate::action::{
    Actor, Error, ErrorData, ErrorKind, InputIssue, Permission, Principal, Read, ReadCx, ReadMeta,
};
use crate::clock::truncate_to_millis;
use crate::id::{TokenId, UserId};
use crate::schema::{FieldPath, Problem, Tier};
use crate::site::SiteRegistry;
use crate::storage::{Exec, StoredJson, Tx, database_error};

/// The text every secret starts with.
pub const SECRET_PREFIX: &str = "oxl_";

/// The leaf actions a token's scopes may hold, in declaration order: never `translate` or `move`.
pub(crate) const SCOPE_ACTIONS: [LeafAction; 4] = [
    LeafAction::View,
    LeafAction::Edit,
    LeafAction::Publish,
    LeafAction::Delete,
];

/// The most characters a token's name has, after trimming.
const NAME_MAX: u32 = 80;

/// The message keys of the token form rules. The admin's two bundles ship their texts; a problem
/// carries only the key.
///
/// - `tokens.nameTaken`: "You already have a token with this name." / "Je hebt al een token met
///   deze naam."
/// - `tokens.scopeRequired`: "Choose at least one scope." / "Kies minstens één recht."
const NAME_TAKEN: &str = "tokens.nameTaken";
const SCOPE_REQUIRED: &str = "tokens.scopeRequired";

/// A successful authentication stores its time when the stored one is older than this.
const LAST_USE_GRANULARITY: SignedDuration = SignedDuration::from_secs(60);

/// A token whose remaining time is at most this is `soon` to expire.
const SOON: SignedDuration = SignedDuration::from_hours(7 * 24);

/// A token's scopes: a site handle to a list of `view`, `edit`, `publish` and `delete`. The JSON
/// form is `{ "<site>": ["view", "edit"] }`.
pub type TokenScopes = BTreeMap<String, Vec<LeafAction>>;

/// What [`authenticate_token`] resolves a secret to: the token, its owner, its name, the owner's
/// name and the token's scopes. It holds no secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenIdentity {
    /// The token's identifier.
    pub token: TokenId,
    /// The user the token belongs to.
    pub owner: UserId,
    /// The token's name.
    pub name: String,
    /// The owner's name.
    pub owner_name: String,
    /// The token's scopes as stored: a site handle to its leaf actions, `view` with every other
    /// action.
    pub scopes: BTreeMap<String, Vec<LeafAction>>,
}

/// Resolves the secret of an agent token to its identity. `AgentTokenAuth` on `/mcp`, `oxleaf:mcp`
/// and the CLI with `OXLEAF_TOKEN` call it.
///
/// On success the token's `last_used_at` becomes the app clock's now when it is null or more than
/// 60 seconds old, in a transaction of its own; that write is no action, so it adds no audit entry,
/// no event and no write-log entry. The secret is never logged.
///
/// # Errors
///
/// `Unauthenticated`, always with the same message, when the secret does not start with `oxl_`,
/// when no token has its hash (never created, or revoked), when the app clock's now is at or past
/// the token's `expires_at`, and when the owner is not `active`; `Internal` when the database
/// fails.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub async fn authenticate_token(secret: &str) -> Result<TokenIdentity, Error> {
    // A text without the form of a secret was never handed out: its hash is unknown.
    if !is_well_formed(secret) {
        return Err(unauthenticated());
    }
    let storage = super::session::storage().await?;
    let mut tx = storage.begin().await?;
    let now = crate::clock::truncate_to_millis(tx.shared().clock.now());
    let found = find_by_hash(&mut tx, &secret_hash(secret)).await?;
    let Some(found) = found
        .filter(|found| found.owner_status == UserStatus::Active && now < found.record.expires_at)
    else {
        tx.rollback().await?;
        return Err(unauthenticated());
    };
    if found
        .record
        .last_used_at
        .is_none_or(|at| now.duration_since(at) > LAST_USE_GRANULARITY)
    {
        set_last_used(&mut tx, found.record.id, now).await?;
    }
    tx.commit().await?;
    Ok(TokenIdentity {
        token: found.record.id,
        owner: found.record.owner,
        name: found.record.name,
        owner_name: found.owner_name,
        scopes: found.record.scopes,
    })
}

/// The one answer to a secret that does not authenticate.
pub(crate) fn unauthenticated() -> Error {
    Error::new(
        ErrorKind::Unauthenticated,
        "The agent token is not valid.",
        ErrorData::None,
    )
}

/// A new secret: `oxl_` and 43 characters of unpadded base64url from 32 random bytes, with its
/// stored hash. Its `Debug` form shows neither.
///
/// # Errors
///
/// `Internal` when the system has no random bytes.
pub(crate) fn new_secret() -> Result<secret::Secret, Error> {
    let random = secret::Secret::generate()?;
    Ok(secret::Secret::from_token(format!(
        "{SECRET_PREFIX}{}",
        random.token
    )))
}

/// The secret of a token whose text is known (a seed's fixed secret), with its hash.
pub(crate) fn known_secret(text: &str) -> secret::Secret {
    secret::Secret::from_token(text.to_owned())
}

/// Whether a text has the form of a secret: `oxl_` and 43 characters of base64url.
pub(crate) fn is_well_formed(text: &str) -> bool {
    text.strip_prefix(SECRET_PREFIX)
        .is_some_and(secret::is_well_formed)
}

/// The stored form of a secret: the lowercase hex SHA-256 of the whole secret, `oxl_` included.
pub(crate) fn secret_hash(text: &str) -> String {
    secret::hash(text)
}

/// Checks the handles and actions of scopes against the registration.
///
/// # Errors
///
/// `InvalidInput` with code `enum`: for a site handle that is not registered (pointer
/// `/scopes/<site>`), and for an action other than `view`, `edit`, `publish` and `delete`
/// (pointer `/scopes/<site>/<index>`).
pub(crate) fn check_scopes(scopes: &TokenScopes, sites: &SiteRegistry) -> Result<(), Error> {
    for (site, actions) in scopes {
        if sites.site(site).is_none() {
            return Err(invalid(
                &format!("/scopes/{}", pointer_token(site)),
                "enum",
                &format!("No site {site:?} is registered."),
            ));
        }
        if let Some(index) = actions
            .iter()
            .position(|action| !SCOPE_ACTIONS.contains(action))
        {
            return Err(invalid(
                &format!("/scopes/{}/{index}", pointer_token(site)),
                "enum",
                "A token's scopes hold only view, edit, publish and delete.",
            ));
        }
    }
    Ok(())
}

/// The problems of the token form rules, in this order: `name` has 1 to 80 characters after
/// trimming (`validation.required`, `validation.maxLength` with `max`), the owner has no other
/// token with that name (`tokens.nameTaken`), and at least one site has at least one action
/// (`tokens.scopeRequired` on `scopes`). `name` is the trimmed name.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn form_problems(
    tx: &mut Tx,
    owner: UserId,
    name: &str,
    scopes: &TokenScopes,
) -> Result<Vec<Problem>, Error> {
    let mut problems = Vec::new();
    let length = name.chars().count();
    if length == 0 {
        problems.push(Problem::new(
            FieldPath::from("name"),
            "validation.required",
            Tier::Save,
        ));
    } else if length > NAME_MAX as usize {
        problems.push(
            Problem::new(FieldPath::from("name"), "validation.maxLength", Tier::Save)
                .with("max", NAME_MAX),
        );
    } else if name_taken(tx, owner, name).await? {
        problems.push(Problem::new(
            FieldPath::from("name"),
            NAME_TAKEN,
            Tier::Save,
        ));
    }
    if scopes.values().all(Vec::is_empty) {
        problems.push(Problem::new(
            FieldPath::from("scopes"),
            SCOPE_REQUIRED,
            Tier::Save,
        ));
    }
    Ok(problems)
}

/// `ValidationFailed` with the problems of the token form rules.
pub(crate) fn form_failed(problems: Vec<Problem>) -> Error {
    Error::new(
        ErrorKind::ValidationFailed,
        "The token breaks the form rules.",
        ErrorData::ValidationFailed { problems },
    )
}

/// The scopes as a token stores them: `view` added to every site that has another action, each
/// action once and in declaration order, and a site without an action left out.
pub(crate) fn with_view(scopes: &TokenScopes) -> TokenScopes {
    scopes
        .iter()
        .filter(|(_, actions)| !actions.is_empty())
        .map(|(site, actions)| {
            let held: Vec<LeafAction> = SCOPE_ACTIONS
                .into_iter()
                .filter(|action| *action == LeafAction::View || actions.contains(action))
                .collect();
            (site.clone(), held)
        })
        .collect()
}

/// Whether at least one site and action of the scopes is not held by the owner, whose access `held`
/// is (`scopes_exceeded`): a site's leaf actions are the union over the owner's assignments that
/// cover it, a panel-limited one included.
pub(crate) fn exceeds(scopes: &TokenScopes, held: &AccessSummary) -> bool {
    scopes.iter().any(|(site, actions)| {
        let on_site = held.sites.iter().find(|access| access.site == *site);
        actions
            .iter()
            .any(|action| !on_site.is_some_and(|access| access.leaf_actions.contains(action)))
    })
}

/// A reference token of a JSON Pointer (RFC 6901): `~` as `~0`, `/` as `~1`.
fn pointer_token(text: &str) -> String {
    text.replace('~', "~0").replace('/', "~1")
}

fn invalid(pointer: &str, code: &str, message: &str) -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        message,
        ErrorData::InvalidInput {
            issues: vec![InputIssue {
                pointer: pointer.to_owned(),
                code: code.to_owned(),
                message: message.to_owned(),
            }],
        },
    )
}

/// A token as `oxleaf_tokens` stores it, without its secret hash and insertion order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TokenRecord {
    pub(crate) id: TokenId,
    pub(crate) owner: UserId,
    pub(crate) name: String,
    /// As stored: `view` with every other action, in declaration order.
    pub(crate) scopes: TokenScopes,
    pub(crate) created_at: Timestamp,
    pub(crate) expires_at: Timestamp,
    pub(crate) last_used_at: Option<Timestamp>,
}

/// A token found by its secret's hash, with what authentication needs of its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoundToken {
    pub(crate) record: TokenRecord,
    pub(crate) owner_name: String,
    pub(crate) owner_status: UserStatus,
}

/// The error of a failed statement: `Unavailable` for a busy database, else `Internal`.
fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

/// The builder on `oxleaf_tokens`, a crate-private model, on `exec`.
fn tokens(exec: &Exec<'_>) -> Result<Builder, Error> {
    Ok(exec.table(models::Token::META.table)?)
}

impl From<models::Token> for TokenRecord {
    fn from(row: models::Token) -> TokenRecord {
        TokenRecord {
            id: row.id,
            owner: row.user_id,
            name: row.name,
            scopes: row.scopes.0,
            created_at: row.created_at,
            expires_at: row.expires_at,
            last_used_at: row.last_used_at,
        }
    }
}

/// A row of the token columns of a join with the owner's `owner_name` and `owner_status`.
impl FromRow for FoundToken {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        let scopes = row.try_get::<StoredJson>("scopes")?.0;
        let status = row.try_get::<String>("owner_status")?;
        Ok(FoundToken {
            record: TokenRecord {
                id: row.try_get("id")?,
                owner: row.try_get("user_id")?,
                name: row.try_get("name")?,
                scopes: serde_json::from_value(scopes).map_err(|error| {
                    laravel::Error::msg(format!("oxleaf_tokens.scopes: {error}"))
                })?,
                created_at: row.try_get("created_at")?,
                expires_at: row.try_get("expires_at")?,
                last_used_at: row.try_get("last_used_at")?,
            },
            owner_name: row.try_get("owner_name")?,
            owner_status: status.parse().map_err(|_| {
                laravel::Error::msg(format!("oxleaf_users.status holds {status:?}"))
            })?,
        })
    }
}

/// Inserts a token with the hash of its secret, inside the scope of `tx`. The database assigns
/// its insertion order `seq`.
///
/// # Errors
///
/// The storage errors of the write (a second token of the owner with the name, or a second token
/// with the hash, breaks a unique index).
pub(crate) async fn insert(tx: &mut Tx, token: &TokenRecord, hash: &str) -> Result<(), Error> {
    let row = values! {
        id: token.id,
        user_id: token.owner,
        name: token.name.as_str(),
        secret_hash: hash,
        scopes: Value::json(&token.scopes),
        created_at: truncate_to_millis(token.created_at),
        expires_at: truncate_to_millis(token.expires_at),
        last_used_at: token.last_used_at.map(truncate_to_millis),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        tokens(&tx.framework())?
            .insert(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The token whose secret has this hash, with its owner's name and status, if any.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn find_by_hash(tx: &mut Tx, hash: &str) -> Result<Option<FoundToken>, Error> {
    tx.scope(async |tx| -> Result<Option<FoundToken>, Error> {
        tx.framework()
            .table(&format!("{} as t", models::Token::META.table))?
            .join(
                format!("{} as u", models::User::META.table),
                col("u.id").eq(col("t.user_id")),
            )
            .select([
                "t.id",
                "t.user_id",
                "t.name",
                "t.scopes",
                "t.created_at",
                "t.expires_at",
                "t.last_used_at",
                "u.name as owner_name",
                "u.status as owner_status",
            ])
            .filter(col("t.secret_hash").eq(hash))
            .first()
            .await
            .map_err(query_error)
    })
    .await
}

/// The token with this identifier, if any, read inside the scope of `tx`.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn get(tx: &mut Tx, id: TokenId) -> Result<Option<TokenRecord>, Error> {
    tx.scope(async |tx| get_in(&mut tx.framework(), id).await)
        .await
}

/// The token with this identifier, if any, on any `Exec`: inside a `Tx`'s scope
/// (`tx.framework()`), or through the `storage::Reader`.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn get_in(exec: &mut Exec<'_>, id: TokenId) -> Result<Option<TokenRecord>, Error> {
    let row: Option<models::Token> = tokens(exec)?
        .filter(models::Token::id.eq(id))
        .first()
        .await
        .map_err(query_error)?;
    Ok(row.map(TokenRecord::from))
}

/// The tokens of a user, newest first: by `created_at` descending, then by insertion order
/// descending.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn list_by_owner_in(
    exec: &mut Exec<'_>,
    owner: UserId,
) -> Result<Vec<TokenRecord>, Error> {
    let rows: Vec<models::Token> = tokens(exec)?
        .filter(models::Token::user_id.eq(owner))
        .order_by(models::Token::created_at.desc())
        .order_by(models::Token::seq.desc())
        .get()
        .await
        .map_err(query_error)?;
    Ok(rows.into_iter().map(TokenRecord::from).collect())
}

/// Every token of every user in one query, newest first, as [`list_by_owner_in`] orders one
/// owner's.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn list_all_in(exec: &mut Exec<'_>) -> Result<Vec<TokenRecord>, Error> {
    let rows: Vec<models::Token> = tokens(exec)?
        .order_by(models::Token::created_at.desc())
        .order_by(models::Token::seq.desc())
        .get()
        .await
        .map_err(query_error)?;
    Ok(rows.into_iter().map(TokenRecord::from).collect())
}

/// Deletes a token; returns whether it existed.
///
/// # Errors
///
/// The storage errors of the write.
pub(crate) async fn delete(tx: &mut Tx, id: TokenId) -> Result<bool, Error> {
    let deleted = tx
        .scope(async |tx| -> Result<u64, Error> {
            tokens(&tx.framework())?
                .filter(models::Token::id.eq(id))
                .delete()
                .await
                .map_err(query_error)
        })
        .await?;
    Ok(deleted == 1)
}

/// Whether the owner has a token with exactly this name.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn name_taken(tx: &mut Tx, owner: UserId, name: &str) -> Result<bool, Error> {
    tx.scope(async |tx| -> Result<bool, Error> {
        tokens(&tx.framework())?
            .filter(models::Token::user_id.eq(owner) & models::Token::name.eq(name))
            .exists()
            .await
            .map_err(query_error)
    })
    .await
}

/// Sets the time of a token's last use.
async fn set_last_used(tx: &mut Tx, id: TokenId, at: Timestamp) -> Result<(), Error> {
    tx.scope(async |tx| -> Result<(), Error> {
        tokens(&tx.framework())?
            .filter(models::Token::id.eq(id))
            .update(values! { last_used_at: truncate_to_millis(at) })
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The identifiers of `ids` that are stored tokens: the `target.state` of an audit entry whose
/// target is a token (`gone` once revoked).
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn existing_in(
    exec: &mut Exec<'_>,
    ids: &[uuid::Uuid],
) -> Result<HashSet<uuid::Uuid>, Error> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let rows: Vec<uuid::Uuid> = tokens(exec)?
        .filter(col("id").is_in(ids.to_vec()))
        .pluck("id")
        .await
        .map_err(query_error)?;
    Ok(rows.into_iter().collect())
}

/// The input of `token_list`: the tokens of one user, newest first.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct TokenList {
    /// The owner whose tokens are listed; the reading user when absent. Another user's tokens
    /// need the capability tokens.manage_all.
    #[serde(default)]
    pub user: Option<UserId>,
}

/// What `token_list` returns: `{ items }`, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TokenItems {
    /// The tokens, newest first.
    pub items: Vec<TokenSummary>,
}

/// One token of `token_list`. It never holds the secret or its hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TokenSummary {
    /// The token's identifier.
    pub id: TokenId,
    /// The token's name.
    pub name: String,
    /// The user the token belongs to.
    pub owner: TokenOwner,
    /// As stored: `view` with every other action.
    pub scopes: BTreeMap<String, Vec<LeafAction>>,
    /// When the token was created.
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub created_at: Timestamp,
    /// When the token expires.
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub expires_at: Timestamp,
    /// `null` until the first use.
    #[serde(serialize_with = "opt_wire_time")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub last_used_at: Option<Timestamp>,
    /// How close the token is to its expiry, at the app clock's now.
    pub expiry: TokenExpiry,
    /// At least one site and action of the scopes is not held by the owner now.
    pub scopes_exceeded: bool,
}

/// The owner of a token, with the owner's name now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TokenOwner {
    /// The owner's identifier.
    pub user: UserId,
    /// The owner's name now.
    pub name: String,
}

/// How close a token is to its expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TokenExpiry {
    /// Whether the token is expired, expires soon or neither.
    pub state: ExpiryState,
    /// The remaining time in whole days, rounded down; 0 when expired.
    pub days_left: u32,
}

/// `expired` when now is at or past `expires_at`; `soon` when the remaining time is at most
/// 7 times 24 hours; else `ok`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ExpiryState {
    /// `ok`: more than 7 times 24 hours remain.
    Ok,
    /// `soon`: the remaining time is at most 7 times 24 hours.
    Soon,
    /// `expired`: now is at or past `expires_at`.
    Expired,
}

impl TokenExpiry {
    /// The expiry of a token that expires at `expires_at`, at `now`.
    #[must_use]
    pub fn at(now: Timestamp, expires_at: Timestamp) -> TokenExpiry {
        let left = expires_at.duration_since(now);
        if left <= SignedDuration::ZERO {
            return TokenExpiry {
                state: ExpiryState::Expired,
                days_left: 0,
            };
        }
        TokenExpiry {
            state: if left <= SOON {
                ExpiryState::Soon
            } else {
                ExpiryState::Ok
            },
            days_left: u32::try_from(left.as_hours() / 24).unwrap_or(u32::MAX),
        }
    }
}

/// `token_list`: the tokens of a user, newest first.
impl Read for TokenList {
    type Output = TokenItems;
    const META: ReadMeta = ReadMeta {
        name: "token_list",
        struct_name: "TokenList",
        title: "List agent tokens",
        description: "Lists the agent tokens of a user, newest first, with their scopes, \
                      expiry and last use, never their secrets. Without user it lists the \
                      reading user's own tokens; another user's tokens need the capability \
                      tokens.manage_all. A user actor only.",
        needs: &[Permission::SelfService],
        user_only: true,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<TokenItems, Error> {
        let principal = cx.principal();
        // The actor must be a user. A token never gets here (user only); the `system` actor has no
        // tokens of its own.
        let Actor::User { user: reader } = *principal.actor() else {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "token_list lists a user's tokens; a user actor only.",
                ErrorData::PermissionDenied {
                    permission: None,
                    site: None,
                    reason: None,
                },
            ));
        };
        let owner = self.user.unwrap_or(reader);
        // The capability does not depend on the target, so it comes before the lookup.
        if owner != reader {
            cx.access()
                .capability(principal, Capability::TokensManageAll, None)
                .await?;
        }
        let mut exec = cx.reader().exec();
        let Some(UserRecord { name, .. }) = users::find_user_in(&mut exec, owner).await? else {
            return Err(Error::not_found("user", owner.to_string()));
        };
        let records = list_by_owner_in(&mut exec, owner).await?;
        if records.is_empty() {
            return Ok(TokenItems { items: Vec::new() });
        }
        // What the owner holds now, under any assignment (a panel-limited one included).
        let held = cx.access().summary(&Principal::admin(owner)).await;
        let now = cx.now();
        let items = records
            .into_iter()
            .map(|record| TokenSummary {
                scopes_exceeded: exceeds(&record.scopes, &held),
                expiry: TokenExpiry::at(now, record.expires_at),
                id: record.id,
                name: record.name,
                owner: TokenOwner {
                    user: owner,
                    name: name.clone(),
                },
                scopes: record.scopes,
                created_at: record.created_at,
                expires_at: record.expires_at,
                last_used_at: record.last_used_at,
            })
            .collect();
        Ok(TokenItems { items })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::auth::SiteAccess;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    #[test]
    fn a_new_secret_is_oxl_and_43_base64url_characters_stored_as_its_hex_sha_256() {
        let secret = new_secret().expect("random bytes");

        assert!(secret.token.starts_with("oxl_"), "{}", secret.token);
        assert_eq!(secret.token.len(), 4 + 43);
        assert!(is_well_formed(&secret.token));
        assert_eq!(secret.hash, secret_hash(&secret.token));
        assert_eq!(secret.hash.len(), 64);
        assert_ne!(secret.hash, secret::hash(&secret.token[4..]));
        assert_ne!(new_secret().expect("random bytes"), secret);
        assert_eq!(format!("{secret:?}"), "Secret(..)");
    }

    #[test]
    fn only_oxl_and_43_base64url_characters_have_the_form_of_a_secret() {
        assert!(is_well_formed(
            "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA"
        ));
        assert!(!is_well_formed(
            "fixtureAgentTokenFixtureAgentTokenFixtureAA"
        ));
        assert!(!is_well_formed(
            "OXL_fixtureAgentTokenFixtureAgentTokenFixtureAA"
        ));
        assert!(!is_well_formed(
            "oxl_fixtureAgentTokenFixtureAgentTokenFixtureA"
        ));
        assert!(!is_well_formed(
            "oxl_fixtureAgentTokenFixtureAgentTokenFixtureA="
        ));
        let known = known_secret("oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA");
        assert_eq!(
            known.token,
            "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA"
        );
        assert_eq!(known.hash, secret::hash(&known.token));
    }

    #[test]
    fn the_scopes_are_stored_with_view_in_the_order_of_12_1() {
        let scopes: TokenScopes = serde_json::from_value(json!({
            "demo-nl": ["edit"],
            "demo-en": ["delete", "view", "publish", "publish"],
            "brand-b-en": [],
        }))
        .expect("scopes");

        assert_eq!(
            serde_json::to_value(with_view(&scopes)).expect("serializes"),
            json!({
                "demo-en": ["view", "publish", "delete"],
                "demo-nl": ["view", "edit"],
            })
        );
    }

    #[test]
    fn the_expiry_is_ok_soon_or_expired_with_whole_days_left() {
        let expires = at("2026-12-26T12:00:00Z");
        let expiry = |now: &str| {
            let expiry = TokenExpiry::at(at(now), expires);
            (expiry.state, expiry.days_left)
        };

        assert_eq!(expiry("2026-12-01T12:00:00Z"), (ExpiryState::Ok, 25));
        assert_eq!(expiry("2026-12-18T12:00:00Z"), (ExpiryState::Ok, 8));
        assert_eq!(expiry("2026-12-19T11:59:59Z"), (ExpiryState::Ok, 7));
        assert_eq!(expiry("2026-12-19T12:00:00Z"), (ExpiryState::Soon, 7));
        assert_eq!(expiry("2026-12-26T11:59:59Z"), (ExpiryState::Soon, 0));
        assert_eq!(expiry("2026-12-26T12:00:00Z"), (ExpiryState::Expired, 0));
        assert_eq!(expiry("2027-01-01T00:00:00Z"), (ExpiryState::Expired, 0));
        assert_eq!(
            serde_json::to_value(TokenExpiry::at(at("2026-12-20T12:00:00Z"), expires))
                .expect("serializes"),
            json!({ "state": "soon", "days_left": 6 })
        );
    }

    #[test]
    fn scopes_exceed_what_no_assignment_of_the_owner_allows_on_the_site() {
        let site = |handle: &str, actions: Vec<LeafAction>| SiteAccess {
            site: handle.to_owned(),
            site_group: "demo".to_owned(),
            leaf_actions: actions,
            capabilities: Vec::new(),
            panels: Vec::new(),
        };
        let held = AccessSummary {
            sites: vec![
                site("demo-en", vec![LeafAction::View, LeafAction::Edit]),
                site("demo-nl", vec![LeafAction::View]),
            ],
            capabilities: Vec::new(),
        };
        let scopes = |value| -> TokenScopes { serde_json::from_value(value).expect("scopes") };

        assert!(!exceeds(
            &scopes(json!({ "demo-en": ["view", "edit"] })),
            &held
        ));
        assert!(!exceeds(&scopes(json!({ "demo-nl": ["view"] })), &held));
        assert!(exceeds(
            &scopes(json!({ "demo-nl": ["view", "edit"] })),
            &held
        ));
        assert!(exceeds(&scopes(json!({ "brand-b-en": ["view"] })), &held));
        assert!(!exceeds(&TokenScopes::new(), &held));
    }

    #[test]
    fn a_pointer_into_the_scopes_escapes_the_site_handle() {
        assert_eq!(pointer_token("demo-en"), "demo-en");
        assert_eq!(pointer_token("a/b~c"), "a~1b~0c");
    }

    #[test]
    fn token_list_takes_an_optional_user_and_no_other_member() {
        assert_eq!(
            serde_json::from_value::<TokenList>(json!({})).ok(),
            Some(TokenList { user: None })
        );
        assert!(serde_json::from_value::<TokenList>(json!({ "secret": "x" })).is_err());
    }
}

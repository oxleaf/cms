//! The audit log: one entry per committed change, written in the change's own transaction,
//! append-only, read newest first.
//!
//! - [`ActorRef`] is how every record names its actor.
//! - [`AuditLog`] is the log: [`append`](AuditLog::append) inside the caller's `Tx`,
//!   [`list`](AuditLog::list) with filters and [`get`](AuditLog::get) by sequence number.
//!   `OxleafServiceProvider` registers one as a singleton of the app's container.
//! - The dispatcher of `oxleaf::action` appends the entry of every changed action; the seed writer
//!   of the test kit appends the entries a seed lists.
//! - The reads `audit_list` ([`AuditList`]) and `audit_get` ([`AuditGet`]) of the read registry
//!   read it for a principal that holds `audit.view`.
//!
//! The table's name occurs only in this module and in its migration.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod entry;
mod read;
mod state;
mod store;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use self::entry::{
    ActorType, AuditCode, AuditEntry, AuditList, AuditTarget, AuditTargetDraft, ExtensionKey,
    NewAuditEntry, TargetKind, TargetState, UnknownAuditCode,
};
pub use self::read::AuditGet;
#[cfg(feature = "testing")]
pub(crate) use self::store::STORED_ROW;
use self::store::StoredEntry;
use crate::action::Error;
use crate::id::{TokenId, UserId};
/// The page of a paged read, which `audit_list` returns.
pub use crate::query::Page;
use crate::site::SiteRegistry;
use crate::storage::{Reader, Tx};

/// The number of entries on one page of [`AuditLog::list`].
pub const PER_PAGE: u32 = 50;

/// The audit log of an app. Resolve it from the app's container: `container.resolve::<AuditLog>()`.
///
/// Its reads run on the app's default connection, like permission evaluation: they see committed
/// state, or the state of the framework transaction their task runs in.
pub struct AuditLog {
    reader: Reader,
    /// The registered extensions, whose audit codes the `action` filter knows.
    extensions: Arc<crate::action::Extensions>,
}

impl std::fmt::Debug for AuditLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditLog").finish_non_exhaustive()
    }
}

/// The audit log over a reader of the app's default connection, with the registered extensions.
pub(crate) fn open(reader: Reader, extensions: Arc<crate::action::Extensions>) -> AuditLog {
    AuditLog { reader, extensions }
}

/// The app's one `AuditLog`, which appends inside the caller's transaction and reads on the default
/// connection.
#[laravel::container::singleton]
async fn audit_log(container: laravel::container::Container) -> laravel::Result<AuditLog> {
    Ok(open(
        crate::install::storage_reader(&container).await?,
        container.resolve::<crate::action::Extensions>().await?,
    ))
}

impl AuditLog {
    /// Appends one entry inside `tx`, the transaction of the change it records, and returns its
    /// sequence number. The entry exists exactly when `tx` commits.
    ///
    /// # Errors
    ///
    /// `Internal` when `details` is not a JSON object; the storage errors of the write
    /// (`Unavailable` for a busy database, else `Internal`).
    pub async fn append(&self, tx: &mut Tx, entry: NewAuditEntry) -> Result<u64, Error> {
        store::insert(tx, &entry).await
    }

    /// One page of the entries that match `filter`, newest first: `at` descending, then the
    /// sequence number descending; [`PER_PAGE`] entries per page. `target.state` is looked up
    /// now.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for an audit code that is neither a core code nor one a registered
    /// extension declares, for a site handle the app does not know or for a page below 1; the
    /// storage errors of the reads.
    pub async fn list(&self, filter: AuditList) -> Result<Page<AuditEntry>, Error> {
        check_filter(&filter, &self.reader.shared().sites, &self.extensions)?;
        let page = filter.page.unwrap_or(1);
        let mut exec = self.reader.exec();
        let matching = store::matching(&exec, &filter)?;
        let total = store::count(&matching).await?;
        let offset = u64::from(page - 1) * u64::from(PER_PAGE);
        let stored = if offset < total {
            store::page(&matching, PER_PAGE, offset).await?
        } else {
            Vec::new()
        };
        let states = state::states(&mut exec, &stored).await?;
        Ok(Page {
            items: stored
                .into_iter()
                .map(|stored| with_state(stored, &states))
                .collect(),
            total,
            page,
            per_page: PER_PAGE,
        })
    }

    /// The entry with sequence number `seq`, its `target.state` looked up now.
    ///
    /// # Errors
    ///
    /// `NotFound` (resource `audit_entry`) for a number no entry has; the storage errors of the
    /// reads.
    pub async fn get(&self, seq: u64) -> Result<AuditEntry, Error> {
        let mut exec = self.reader.exec();
        let stored = store::by_seq(&exec, seq)
            .await?
            .ok_or_else(|| store::not_found(seq))?;
        let stored = [stored];
        let states = state::states(&mut exec, &stored).await?;
        let [stored] = stored;
        Ok(with_state(stored, &states))
    }
}

/// The values of a filter that the types do not check: an audit code that is a core code or a
/// registered extension's, a known site handle and a page from 1.
fn check_filter(
    filter: &AuditList,
    sites: &Arc<SiteRegistry>,
    extensions: &crate::action::Extensions,
) -> Result<(), Error> {
    if let Some(AuditCode::Extension(key)) = &filter.action
        && !extensions.knows_audit_code(key.as_str())
    {
        return Err(store::invalid(
            "/action",
            "enum",
            &format!("Unknown audit code {:?}.", key.as_str()),
        ));
    }
    if let Some(site) = &filter.site
        && sites.site(site).is_none()
    {
        return Err(store::invalid(
            "/site",
            "enum",
            &format!("Unknown site {site:?}."),
        ));
    }
    if filter.page == Some(0) {
        return Err(store::invalid("/page", "range", "The page starts at 1."));
    }
    Ok(())
}

/// The entry of a stored row with its target's state.
fn with_state(
    stored: StoredEntry,
    states: &std::collections::HashMap<(TargetKind, uuid::Uuid), TargetState>,
) -> AuditEntry {
    let StoredEntry { seq, entry } = stored;
    AuditEntry {
        seq,
        at: entry.at,
        actor: entry.actor,
        source: entry.source,
        code: entry.code,
        action: entry.action,
        target: entry.target.map(|target| AuditTarget {
            state: target
                .id
                .and_then(|id| states.get(&(target.kind.clone(), id)).copied())
                .unwrap_or(TargetState::Exists),
            kind: target.kind,
            id: target.id,
            label: target.label,
        }),
        site: entry.site,
        site_group: entry.site_group,
        details: entry.details,
    }
}

/// Who acted: the actor kinds. The wire form is lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ActorKind {
    /// `user`: a user acting in person.
    User,
    /// `token`: an agent token, acting for its owner.
    Token,
    /// `system`: Oxleaf's own code where no user can act.
    System,
    /// An extension's own code.
    Extension,
}

impl ActorKind {
    /// The wire form: `"user"`, `"token"`, `"system"` or `"extension"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ActorKind::User => "user",
            ActorKind::Token => "token",
            ActorKind::System => "system",
            ActorKind::Extension => "extension",
        }
    }

    /// The kind of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<ActorKind> {
        [
            ActorKind::User,
            ActorKind::Token,
            ActorKind::System,
            ActorKind::Extension,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
    }
}

/// How every record names its actor: revisions, audit entries, trash items, stale-version
/// answers and presence. Names are stored with the record, so a record stays readable after a
/// token is revoked or a user is renamed.
///
/// The JSON form leaves out the members that are `None`: `{ "kind": "user", "user": id, "name": "…"
/// }`, `{ "kind": "token", "token": id, "user": owner id, "name": "…", "token_name": "…" }`, `{
/// "kind": "system" }` or `{ "kind": "extension", "namespace": "shop" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ActorRef {
    /// `user`, `token`, `system` or `extension`.
    pub kind: ActorKind,
    /// The user; for a token, its owner; `None` for the system actor and an extension.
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
    /// Only for kind `extension`: the extension's namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

/// The actor reference of stored actor columns, as a `stale_version` error or a record names the
/// last writer of a row: `kind` `user` with the user's identifier, `token` with the token's (its
/// name, its owner and the owner's name), `extension` (without a namespace: the caller sets its
/// own), anything else the system actor. The names are the ones the users and tokens tables hold
/// now, read through `tx`, so a change in the same transaction is seen; a token that is gone keeps
/// only its identifier. Core stores its own writers' columns the same way.
///
/// # Errors
///
/// The storage errors of the reads.
pub async fn actor_ref(
    tx: &mut crate::storage::Tx,
    kind: &str,
    id: Option<uuid::Uuid>,
) -> Result<ActorRef, Error> {
    if kind == "extension" {
        return Ok(ActorRef {
            kind: ActorKind::Extension,
            user: None,
            name: None,
            token: None,
            token_name: None,
            namespace: None,
        });
    }
    tx.scope(async |tx| {
        crate::asset::rows::actor_ref(
            &mut tx.framework(),
            kind,
            id,
            &mut std::collections::HashMap::new(),
        )
        .await
    })
    .await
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
            namespace: None,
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
            namespace: None,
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
            namespace: None,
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

        let extension = ActorRef {
            kind: ActorKind::Extension,
            user: None,
            name: None,
            token: None,
            token_name: None,
            namespace: Some("shop".to_owned()),
        };
        let json = serde_json::to_value(&extension).expect("serializes");
        assert_eq!(json, json!({ "kind": "extension", "namespace": "shop" }));
        assert_eq!(
            serde_json::from_value::<ActorRef>(json).expect("reads"),
            extension
        );
    }
}

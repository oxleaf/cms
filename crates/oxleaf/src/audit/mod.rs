//! The audit log (docs/spec/editorial-access.md 14): one entry per committed change, written in
//! the change's own transaction, append-only, read newest first.
//!
//! - [`ActorRef`] is how every record names its actor (editorial-access.md 2.4).
//! - [`AuditLog`] is the log: [`append`](AuditLog::append) inside the caller's `Tx`,
//!   [`list`](AuditLog::list) with the filters of 14.3 and [`get`](AuditLog::get) by sequence
//!   number. `OxleafServiceProvider` registers one as a singleton of the app's container.
//! - The dispatcher of `oxleaf::action` appends the entry of every changed action
//!   (docs/spec/actions.md 3.4 step 8); the seed writer of the test kit appends the entries a seed
//!   lists.
//! - The reads `audit_list` ([`AuditList`]) and `audit_get` ([`AuditGet`]) of the read registry
//!   read it for a principal that holds `audit.view` (14.3).
//!
//! The table's name occurs only in this module and in its migration (AC-AUDLOG-17).

// Every operation of this module returns `oxleaf::Error`, the one error type of
// docs/spec/actions.md 4.1, whose members the spec fixes.
#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose shape docs/spec/actions.md 4.1 fixes"
)]

mod entry;
mod read;
mod state;
mod store;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use self::entry::{
    ActorType, AuditCode, AuditEntry, AuditList, AuditTarget, AuditTargetDraft, NewAuditEntry,
    Page, TargetKind, TargetState, UnknownAuditCode,
};
pub use self::read::AuditGet;
use self::store::{Condition, StoredEntry};
use crate::action::Error;
use crate::id::{TokenId, UserId};
use crate::site::SiteRegistry;
use crate::storage::{Reader, Tx};

/// The number of entries on one page of [`AuditLog::list`] (editorial-access.md 14.3).
pub const PER_PAGE: u32 = 50;

/// The audit log of an app (editorial-access.md 14.2). Resolve it from the app's container:
/// `container.resolve::<AuditLog>()`.
///
/// Its reads run on committed state outside any transaction, like permission evaluation, so the
/// dispatcher's open `Tx` (which holds SQLite's write lock) does not block them.
pub struct AuditLog {
    reader: Reader,
}

impl std::fmt::Debug for AuditLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditLog").finish_non_exhaustive()
    }
}

/// The audit log over a reader of the app's default connection.
pub(crate) fn open(reader: Reader) -> AuditLog {
    AuditLog { reader }
}

/// The app's one `AuditLog` (14.2), which appends inside the caller's transaction and reads
/// committed state outside any transaction.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
#[laravel::container::singleton]
async fn audit_log(container: laravel::container::Container) -> laravel::Result<AuditLog> {
    Ok(open(crate::install::committed_reader(&container).await?))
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
    /// `InvalidInput` for a site handle the app does not know or a page below 1; the storage
    /// errors of the reads.
    pub async fn list(&self, filter: AuditList) -> Result<Page<AuditEntry>, Error> {
        check_filter(&filter, &self.reader.shared().sites)?;
        let page = filter.page.unwrap_or(1);
        let mut exec = self.reader.exec();
        let condition = Condition::of(&filter, exec.backend());
        let total = store::count(&mut exec, &condition).await?;
        let offset = u64::from(page - 1) * u64::from(PER_PAGE);
        let stored = if offset < total {
            store::page(&mut exec, &condition, PER_PAGE, offset).await?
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
        let stored = store::by_seq(&mut exec, seq)
            .await?
            .ok_or_else(|| store::not_found(seq))?;
        let stored = [stored];
        let states = state::states(&mut exec, &stored).await?;
        let [stored] = stored;
        Ok(with_state(stored, &states))
    }
}

/// The values of a filter that the types do not check (editorial-access.md 14.3): a known site
/// handle and a page from 1.
fn check_filter(filter: &AuditList, sites: &Arc<SiteRegistry>) -> Result<(), Error> {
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
                .and_then(|id| states.get(&(target.kind, id)).copied())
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

/// Who acted: the actor kinds of docs/spec/architecture.md 5.6. The wire form is lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ActorKind {
    User,
    Token,
    System,
}

impl ActorKind {
    /// The wire form: `"user"`, `"token"` or `"system"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ActorKind::User => "user",
            ActorKind::Token => "token",
            ActorKind::System => "system",
        }
    }

    /// The kind of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<ActorKind> {
        [ActorKind::User, ActorKind::Token, ActorKind::System]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// How every record names its actor: revisions, audit entries, trash items, stale-version
/// answers and presence. Names are stored with the record, so a record stays readable after a
/// token is revoked or a user is renamed.
///
/// The JSON form (docs/spec/architecture.md 5.15) leaves out the members that are `None`:
/// `{ "kind": "user", "user": id, "name": "…" }`,
/// `{ "kind": "token", "token": id, "user": owner id, "name": "…", "token_name": "…" }` or
/// `{ "kind": "system" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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

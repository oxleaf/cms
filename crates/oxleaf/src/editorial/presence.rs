//! Presence: who else has a leaf open. The read `presence_poll` returns the working draft's
//! version, status, last writer and time on a site, and the other users who polled the leaf
//! lately, on any site of its group; for a user it also records the poll.
//!
//! Presence is information only, never a lock. It lives in `oxleaf_presence`, one row per user and
//! leaf, read and written with the framework's query builder inside the scope of a transaction of
//! its own. The table's key is two columns, which a framework model cannot have, so the rows are
//! read into a `FromRow` struct.
//!
//! A user stays listed while two tests hold: the time test (the last poll is less than three poll
//! intervals before the app clock's now) and the missed-poll test, which counts in the caller's
//! row how many polls in a row the other user's `beat` stood still. The second test does not
//! depend on time, so it also holds while a test clock stands still.

use std::collections::BTreeMap;
use std::sync::Arc;

use laravel::db::{FromRow, Json, Value, col, values};
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::Status;
use super::read::{VIEW, site_of};
use crate::action::{Actor, Error, Handle, Read, ReadCx, ReadMeta};
use crate::audit::ActorRef;
use crate::auth::LeafAction;
use crate::clock::truncate_to_millis;
use crate::id::{LeafId, UserId};
use crate::storage::{
    Exec, LeafSummary as Stored, Storage, StorageError, Tx, Version, database_error,
};

/// The table of this module.
const TABLE: &str = "oxleaf_presence";

/// How many polls in a row a user's `beat` may stand still before the caller stops listing them.
const MISSED_POLLS: u32 = 3;

/// How many poll intervals after a user's last poll the user is gone.
const POLL_INTERVALS: i64 = 3;

/// How long a presence row is kept after its last poll: `auth.prune` deletes older rows.
const KEPT: SignedDuration = SignedDuration::from_hours(1);

/// The input of `presence_poll`: one leaf on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PresencePoll {
    /// The leaf to poll.
    pub leaf: LeafId,
    /// The handle of the site the leaf is open on.
    pub site: Handle,
}

/// What `presence_poll` returns. Every member that does not apply is `null`: for a leaf in the
/// trash only `trashed` is set, and for a localization without a document `version`,
/// `updated_at` and `updated_by` are `null` and `status` is `disabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct PresenceState {
    /// The working draft's version on the site.
    pub version: Option<Version>,
    /// The status of the leaf on the site.
    pub status: Option<Status>,
    /// The time of the last write of the working draft.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub updated_at: Option<Timestamp>,
    /// Who wrote the working draft last, with the names stored then.
    pub updated_by: Option<ActorRef>,
    /// Who moved the leaf to the trash, and when.
    pub trashed: Option<TrashedInfo>,
    /// The other users who have the leaf open, on any site of its group, ordered by name. Never
    /// the caller.
    pub present: Vec<PresentUser>,
}

/// Who moved a leaf to the trash, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TrashedInfo {
    /// Who moved the leaf to the trash, with the names stored then.
    pub by: ActorRef,
    /// When the leaf was moved to the trash.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub at: Timestamp,
}

/// Another user who has the leaf open: the site of their latest poll.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct PresentUser {
    /// The other user's identifier.
    pub user: UserId,
    /// The other user's name.
    pub name: String,
    /// The handle of the site of the user's latest poll.
    pub site: String,
}

/// `presence_poll`: `view` on the leaf on the site.
impl Read for PresencePoll {
    type Output = PresenceState;
    const META: ReadMeta = ReadMeta {
        name: "presence_poll",
        struct_name: "PresencePoll",
        title: "Poll the presence on a leaf",
        description: "Returns the working draft's version, status, last writer and time of a \
                      leaf on one site, whether the leaf is in the trash, and the other users \
                      who have it open on any site of its group. A user is recorded as present; \
                      an agent token gets the same answer and is never recorded.",
        needs: VIEW,
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<PresenceState, Error> {
        let site = site_of(cx, &self.site)?;
        let head = cx
            .storage()
            .head(self.leaf, site.handle())
            .await?
            .ok_or_else(|| Error::not_found("leaf", self.leaf.to_string()))?;
        cx.access()
            .leaf(cx.principal(), LeafAction::View, self.leaf, site.handle())
            .await?;

        if head.trashed_in.is_some() {
            // Nothing is recorded and nobody is listed for a leaf in the trash.
            let trashed = trashed_info(cx, &head)
                .await?
                .ok_or_else(|| Error::not_found("leaf", self.leaf.to_string()))?;
            return Ok(PresenceState {
                version: None,
                status: None,
                updated_at: None,
                updated_by: None,
                trashed: Some(trashed),
                present: Vec::new(),
            });
        }

        let present = match cx.principal().actor() {
            Actor::User { user } => {
                cx.presence()
                    .poll(*user, self.leaf, site.handle(), cx.now())
                    .await?
            }
            Actor::Token { .. } | Actor::System | Actor::Extension { .. } => Vec::new(),
        };
        let documented = head.version.is_some();
        Ok(PresenceState {
            version: head.version,
            status: Some(if documented {
                head.status
            } else {
                Status::Disabled
            }),
            updated_at: head.draft_updated_at.filter(|_| documented),
            updated_by: head
                .draft_actor
                .filter(|_| documented)
                .map(|actor| crate::storage::actor_ref(actor, &head.draft_actor_names)),
            trashed: None,
            present,
        })
    }
}

/// Who moved the leaf of `head` to the trash, and when: the record of its trash item. Without a
/// record there is no answer, and the read answers as every other read does for a leaf in the
/// trash.
async fn trashed_info(cx: &ReadCx<'_>, head: &Stored) -> Result<Option<TrashedInfo>, Error> {
    let Some(item) = head.trashed_in else {
        return Ok(None);
    };
    let record = super::trash::store::get_on(&cx.reader().exec(), item.as_uuid()).await?;
    Ok(record.map(|record| TrashedInfo {
        by: record.by,
        at: record.trashed_at,
    }))
}

/// The presence store over the app's storage, with the app's poll interval.
pub(crate) struct PresenceStore {
    storage: Arc<dyn Storage>,
    /// Three poll intervals: a user whose last poll is at least this long before now is gone.
    window: SignedDuration,
}

impl std::fmt::Debug for PresenceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresenceStore")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

/// A row of `oxleaf_presence`, without its leaf.
#[derive(FromRow)]
struct Row {
    user_id: UserId,
    site: String,
    beat: i64,
    last_seen_at: Timestamp,
    observed: Json<Observed>,
}

/// What a user last saw of the others, keyed by their user identifier.
type Observed = BTreeMap<String, Seen>;

/// What a user saw of another user at their latest poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    /// The other user's `beat`.
    beat: i64,
    /// How many polls in a row the `beat` stood still.
    misses: u32,
}

impl PresenceStore {
    /// The store of `storage`, for polls every `poll_interval_ms` milliseconds.
    pub(crate) fn new(storage: Arc<dyn Storage>, poll_interval_ms: u32) -> PresenceStore {
        PresenceStore {
            storage,
            window: SignedDuration::from_millis(POLL_INTERVALS * i64::from(poll_interval_ms)),
        }
    }

    /// Records a poll of `user` for `leaf` on `site` at `now`, and returns the other users it lists
    /// for the leaf, on any site, ordered by name and then by email key. The caller's row gets
    /// `beat` plus 1, `last_seen_at` now, the site, and what the caller saw of the others. One
    /// transaction of its own; the caller's row stays locked until it ends.
    ///
    /// # Errors
    ///
    /// `Unavailable` for a busy database, else `Internal`, when a statement fails.
    pub(crate) async fn poll(
        &self,
        user: UserId,
        leaf: LeafId,
        site: &str,
        now: Timestamp,
    ) -> Result<Vec<PresentUser>, Error> {
        let now = truncate_to_millis(now);
        let window = self.window;
        let mut tx = self.storage.begin().await?;
        let present = tx
            .scope(async |tx| -> Result<Vec<PresentUser>, Error> {
                let mut exec = tx.framework();
                let own = col("user_id").eq(user) & col("leaf_id").eq(leaf);
                exec.table(TABLE)?
                    .insert_or_ignore(values! {
                        user_id: user,
                        leaf_id: leaf,
                        site: site,
                        beat: 0_i64,
                        last_seen_at: now,
                        observed: Value::json(Observed::new()),
                    })
                    .await
                    .map_err(query_error)?;
                let row: Row = exec
                    .table(TABLE)?
                    .filter(own.clone())
                    .lock_for_update()
                    .first()
                    .await
                    .map_err(query_error)?
                    .ok_or_else(|| {
                        Error::from(StorageError::Database {
                            message: format!("the presence row of {user} on {leaf} is missing"),
                        })
                    })?;
                let others: Vec<Row> = exec
                    .table(TABLE)?
                    .filter(col("leaf_id").eq(leaf) & col("user_id").ne(user))
                    .get()
                    .await
                    .map_err(query_error)?;

                let (observed, listed) = observe(&row.observed.0, &others, now, window);
                exec.table(TABLE)?
                    .filter(own)
                    .update(values! {
                        site: site,
                        beat: row.beat.saturating_add(1),
                        last_seen_at: now,
                        observed: Value::json(&observed),
                    })
                    .await
                    .map_err(query_error)?;
                present(&mut exec, &listed).await
            })
            .await?;
        tx.commit().await?;
        Ok(present)
    }
}

/// Deletes the presence rows of `leaves` inside the scope of `tx`: a leaf that went to the trash or
/// was purged has nobody present.
///
/// # Errors
///
/// The errors of the statement.
pub(crate) async fn remove_leaves(tx: &mut Tx, leaves: &[LeafId]) -> Result<(), Error> {
    for chunk in leaves.chunks(1_000) {
        tx.scope(async |tx| -> Result<(), Error> {
            tx.framework()
                .table(TABLE)?
                .filter(col("leaf_id").is_in(chunk.to_vec()))
                .delete()
                .await
                .map_err(query_error)?;
            Ok(())
        })
        .await?;
    }
    Ok(())
}

/// Deletes the presence rows whose last poll is more than an hour before `now`, on an `Exec` inside
/// the scope of the job's transaction; returns how many went.
///
/// # Errors
///
/// The storage error of the statement.
pub(crate) async fn prune(exec: &Exec<'_>, now: Timestamp) -> Result<u64, StorageError> {
    exec.table(TABLE)?
        .filter(col("last_seen_at").lt(now - KEPT))
        .delete()
        .await
        .map_err(database_error)
}

/// What a poll at `now` sees of the `others`, given what the caller saw `before`: the caller's new
/// `observed`, and the others it lists. A new or changed `beat` resets the misses to 0, an
/// unchanged one adds 1. A user is listed while the misses are below 3 and the last poll is less
/// than `window` before `now`.
fn observe<'a>(
    before: &Observed,
    others: &'a [Row],
    now: Timestamp,
    window: SignedDuration,
) -> (Observed, Vec<&'a Row>) {
    let mut observed = Observed::new();
    let mut listed = Vec::new();
    for other in others {
        let key = other.user_id.to_string();
        let misses = match before.get(&key) {
            Some(seen) if seen.beat == other.beat => seen.misses.saturating_add(1),
            _ => 0,
        };
        observed.insert(
            key,
            Seen {
                beat: other.beat,
                misses,
            },
        );
        if misses < MISSED_POLLS && now.duration_since(other.last_seen_at) < window {
            listed.push(other);
        }
    }
    (observed, listed)
}

/// The listed rows as present users with their names, ordered by name and then by email key. A
/// row whose user is not stored is left out.
async fn present(exec: &mut Exec<'_>, listed: &[&Row]) -> Result<Vec<PresentUser>, Error> {
    let ids: Vec<UserId> = listed.iter().map(|row| row.user_id).collect();
    let mut users = crate::auth::store::users_among(exec, &ids).await?;
    users.sort_by(|a, b| (&a.name, &a.email_key).cmp(&(&b.name, &b.email_key)));
    Ok(users
        .into_iter()
        .filter_map(|user| {
            let row = listed.iter().find(|row| row.user_id == user.id)?;
            Some(PresentUser {
                user: user.id,
                name: user.name,
                site: row.site.clone(),
            })
        })
        .collect())
}

/// The error of a failed statement: `Unavailable` for a busy database, else `Internal`.
fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    fn row(user: UserId, beat: i64, last_seen_at: &str) -> Row {
        Row {
            user_id: user,
            site: "demo-en".to_owned(),
            beat,
            last_seen_at: at(last_seen_at),
            observed: Json(Observed::new()),
        }
    }

    fn listed(rows: &[&Row]) -> Vec<UserId> {
        rows.iter().map(|row| row.user_id).collect()
    }

    const NOW: &str = "2026-12-01T12:00:00Z";

    #[test]
    fn a_beat_that_stands_still_drops_the_user_at_the_fourth_poll() {
        let window = SignedDuration::from_secs(3);
        let eddie = UserId::new();
        let others = [row(eddie, 1, NOW)];
        let mut before = Observed::new();
        let mut answers = Vec::new();
        for _ in 0..4 {
            let (observed, shown) = observe(&before, &others, at(NOW), window);
            answers.push(listed(&shown));
            before = observed;
        }
        assert_eq!(answers, [vec![eddie], vec![eddie], vec![eddie], vec![]]);
        assert_eq!(before[&eddie.to_string()], Seen { beat: 1, misses: 3 });

        // A new beat resets the count.
        let polled_again = [row(eddie, 2, NOW)];
        let (observed, shown) = observe(&before, &polled_again, at(NOW), window);
        assert_eq!(listed(&shown), [eddie]);
        assert_eq!(observed[&eddie.to_string()].misses, 0);
    }

    #[test]
    fn three_poll_intervals_after_the_last_poll_the_user_is_gone() {
        let window = SignedDuration::from_secs(45);
        let eddie = UserId::new();
        let paula = UserId::new();
        let others = [
            row(eddie, 1, "2026-12-01T11:59:15Z"),
            row(paula, 1, "2026-12-01T11:59:15.001Z"),
        ];

        let (observed, shown) = observe(&Observed::new(), &others, at(NOW), window);

        assert_eq!(listed(&shown), [paula]);
        // Both are remembered, so their misses keep counting.
        assert_eq!(observed.len(), 2);
    }

    #[test]
    fn a_user_without_a_row_is_forgotten() {
        let window = SignedDuration::from_secs(3);
        let gone = UserId::new();
        let mut before = Observed::new();
        before.insert(gone.to_string(), Seen { beat: 4, misses: 1 });

        let (observed, shown) = observe(&before, &[], at(NOW), window);

        assert!(shown.is_empty());
        assert!(observed.is_empty());
    }

    #[test]
    fn observed_is_stored_as_the_object_of_user_identifiers() {
        let user: UserId = "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("a user id");
        let mut observed = Observed::new();
        observed.insert(user.to_string(), Seen { beat: 3, misses: 1 });

        assert_eq!(
            serde_json::to_value(&observed).expect("serializes"),
            serde_json::json!({ "0b7c0000-0000-4000-8000-000000000001": { "beat": 3, "misses": 1 } })
        );
    }
}

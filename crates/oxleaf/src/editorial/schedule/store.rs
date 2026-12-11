//! The schedule store: the rows of `oxleaf_schedules`, one per localization with a pending
//! scheduled publish, a pending scheduled unpublish, or both.
//!
//! An action writes the rows with the framework's query builder inside the scope of its `Tx`, so a
//! row commits or rolls back with the documents it belongs to. Reads of leaves look the rows up on
//! the app's connection, batched for a list. This is the only code that names the table besides its
//! migration.

use std::collections::HashMap;

use laravel::db::{FromRow, col, values};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::action::{Error, ErrorData, ErrorKind};
use crate::audit::{ActorKind, ActorRef};
use crate::clock::truncate_to_millis;
use crate::id::{LeafId, TokenId, UserId};
use crate::storage::{Exec, Tx, database_error};

/// The schedules' table.
const TABLE: &str = "oxleaf_schedules";

/// The most leaves one lookup statement names.
const IDS_PER_STATEMENT: usize = 1_000;

/// The pending schedule of one localization, as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub(crate) struct Schedule {
    /// Assigned by the database in insertion order.
    pub(crate) id: i64,
    pub(crate) leaf: LeafId,
    pub(crate) site: String,
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub(crate) publish_at: Option<Timestamp>,
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub(crate) unpublish_at: Option<Timestamp>,
    /// When the schedule was last set.
    #[schemars(with = "crate::time::WireTime")]
    pub(crate) scheduled_at: Timestamp,
    /// Who set it, with the names stored then.
    pub(crate) by: ActorRef,
}

/// One of the two times of a schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Time {
    Publish,
    Unpublish,
}

/// What a schedule is set to: the two times, when, and by whom.
#[derive(Clone, Debug)]
pub(crate) struct NewSchedule<'a> {
    pub(crate) publish_at: Option<Timestamp>,
    pub(crate) unpublish_at: Option<Timestamp>,
    pub(crate) scheduled_at: Timestamp,
    pub(crate) by: &'a ActorRef,
}

/// The schedule of `leaf` on `site`, read inside the scope of `tx`.
///
/// # Errors
///
/// `Unavailable` for a busy database, else `Internal` when the read fails.
pub(crate) async fn read(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<Option<Schedule>, Error> {
    tx.scope(async |tx| -> Result<Option<Schedule>, Error> {
        let row: Option<ScheduleRow> = tx
            .framework()
            .table(TABLE)?
            .filter(col("leaf_id").eq(leaf) & col("site").eq(site))
            .first()
            .await
            .map_err(query_error)?;
        row.map(stored).transpose()
    })
    .await
}

/// Replaces the schedule of `leaf` on `site` inside the scope of `tx`: the row keeps its `id` when
/// it exists, else a new row is inserted. A time the new schedule leaves out is not pending any
/// more.
///
/// # Errors
///
/// `Internal` for a schedule without a time; the errors of the statements.
pub(crate) async fn replace(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    schedule: &NewSchedule<'_>,
) -> Result<(), Error> {
    if schedule.publish_at.is_none() && schedule.unpublish_at.is_none() {
        return Err(internal("a schedule without a publish or unpublish time"));
    }
    let by = schedule.by;
    let publish_at = schedule.publish_at.map(truncate_to_millis);
    let unpublish_at = schedule.unpublish_at.map(truncate_to_millis);
    let scheduled_at = truncate_to_millis(schedule.scheduled_at);
    tx.scope(async |tx| -> Result<(), Error> {
        let exec = tx.framework();
        let updated = exec
            .table(TABLE)?
            .filter(col("leaf_id").eq(leaf) & col("site").eq(site))
            .update(values! {
                publish_at: publish_at,
                unpublish_at: unpublish_at,
                scheduled_at: scheduled_at,
                actor_kind: by.kind.as_str(),
                actor_user_id: by.user,
                actor_token_id: by.token,
                actor_name: actor_name(by),
                actor_token_name: by.token_name.as_deref(),
            })
            .await
            .map_err(query_error)?;
        if updated == 0 {
            exec.table(TABLE)?
                .insert(values! {
                    leaf_id: leaf,
                    site: site,
                    publish_at: publish_at,
                    unpublish_at: unpublish_at,
                    scheduled_at: scheduled_at,
                    actor_kind: by.kind.as_str(),
                    actor_user_id: by.user,
                    actor_token_id: by.token,
                    actor_name: actor_name(by),
                    actor_token_name: by.token_name.as_deref(),
                })
                .await
                .map_err(query_error)?;
        }
        Ok(())
    })
    .await
}

/// Ends one time of the schedule of `leaf` on `site` inside the scope of `tx`: the time is cleared,
/// or the row is deleted when the other time is not pending either. Without a row, or when that time
/// is not pending, nothing changes.
///
/// # Errors
///
/// The errors of the statements.
pub(crate) async fn clear(tx: &mut Tx, leaf: LeafId, site: &str, time: Time) -> Result<(), Error> {
    let Some(schedule) = read(tx, leaf, site).await? else {
        return Ok(());
    };
    let (this, other) = match time {
        Time::Publish => (schedule.publish_at, schedule.unpublish_at),
        Time::Unpublish => (schedule.unpublish_at, schedule.publish_at),
    };
    if this.is_none() {
        return Ok(());
    }
    if other.is_none() {
        delete(tx, leaf, site).await?;
        return Ok(());
    }
    tx.scope(async |tx| -> Result<(), Error> {
        tx.framework()
            .table(TABLE)?
            .filter(col("id").eq(schedule.id))
            .update(match time {
                Time::Publish => values! { publish_at: Option::<Timestamp>::None },
                Time::Unpublish => values! { unpublish_at: Option::<Timestamp>::None },
            })
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Deletes the schedule of `leaf` on `site` inside the scope of `tx`; returns whether there was
/// one.
///
/// # Errors
///
/// The errors of the statement.
pub(crate) async fn delete(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<bool, Error> {
    tx.scope(async |tx| -> Result<bool, Error> {
        let deleted = tx
            .framework()
            .table(TABLE)?
            .filter(col("leaf_id").eq(leaf) & col("site").eq(site))
            .delete()
            .await
            .map_err(query_error)?;
        Ok(deleted > 0)
    })
    .await
}

/// Deletes the schedules of `leaves` on every site inside the scope of `tx`, batched: one read
/// and one delete per thousand leaves. Returns them by the order of `leaves`, then by `id`.
///
/// # Errors
///
/// The errors of the statements.
pub(crate) async fn take_of_leaves(tx: &mut Tx, leaves: &[LeafId]) -> Result<Vec<Schedule>, Error> {
    let mut taken = Vec::new();
    for chunk in leaves.chunks(IDS_PER_STATEMENT) {
        let rows = tx
            .scope(async |tx| -> Result<Vec<ScheduleRow>, Error> {
                let exec = tx.framework();
                let rows: Vec<ScheduleRow> = exec
                    .table(TABLE)?
                    .filter(col("leaf_id").is_in(chunk.to_vec()))
                    .order_by(col("id").asc())
                    .get()
                    .await
                    .map_err(query_error)?;
                exec.table(TABLE)?
                    .filter(col("leaf_id").is_in(chunk.to_vec()))
                    .delete()
                    .await
                    .map_err(query_error)?;
                Ok(rows)
            })
            .await?;
        for row in rows {
            taken.push(stored(row)?);
        }
    }
    taken.sort_by_key(|schedule| {
        (
            leaves.iter().position(|leaf| *leaf == schedule.leaf),
            schedule.id,
        )
    });
    Ok(taken)
}

/// Claims one due time of the schedule `id` inside the scope of `tx`: the time is set to null with
/// a conditional update that matches only while it still holds `due`, the time the runner read.
/// Returns whether this transaction claimed it; `false` means another runner did the work, or the
/// schedule changed since it was read.
///
/// # Errors
///
/// The errors of the statement.
pub(crate) async fn claim(tx: &mut Tx, id: i64, time: Time, due: Timestamp) -> Result<bool, Error> {
    tx.scope(async |tx| -> Result<bool, Error> {
        let table = tx.framework().table(TABLE)?;
        let claimed = match time {
            Time::Publish => {
                table
                    .filter(col("id").eq(id) & col("publish_at").eq(due))
                    .update(values! { publish_at: Option::<Timestamp>::None })
                    .await
            }
            Time::Unpublish => {
                table
                    .filter(col("id").eq(id) & col("unpublish_at").eq(due))
                    .update(values! { unpublish_at: Option::<Timestamp>::None })
                    .await
            }
        }
        .map_err(query_error)?;
        Ok(claimed == 1)
    })
    .await
}

/// Deletes the schedule `id` inside the scope of `tx` when neither of its times is pending any
/// more.
///
/// # Errors
///
/// The errors of the statement.
pub(crate) async fn finish(tx: &mut Tx, id: i64) -> Result<(), Error> {
    tx.scope(async |tx| -> Result<(), Error> {
        tx.framework()
            .table(TABLE)?
            .filter(col("id").eq(id) & col("publish_at").is_null() & col("unpublish_at").is_null())
            .delete()
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The schedules with a time at or before `now`, read through `exec` (the app's connection,
/// outside any transaction), in the order of their `id`.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn due(exec: &Exec<'_>, now: Timestamp) -> Result<Vec<Schedule>, Error> {
    let now = truncate_to_millis(now);
    let rows: Vec<ScheduleRow> = exec
        .table(TABLE)?
        .filter(col("publish_at").le(now) | col("unpublish_at").le(now))
        .order_by(col("id").asc())
        .get()
        .await
        .map_err(query_error)?;
    rows.into_iter().map(stored).collect()
}

/// The earliest pending time of every schedule, a publish or an unpublish, read through `exec` (the
/// app's connection; inside a transaction its task has open, the read joins it); `None` when the
/// table holds no schedule. One statement, whose two subqueries each read one index of the table,
/// so it costs the same however many schedules are pending. Not counted among storage's own
/// statements, like every statement of this table.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn next_due(exec: &mut Exec<'_>) -> Result<Option<Timestamp>, Error> {
    // Two scalar subqueries rather than `MIN(a), MIN(b)` of one scan: SQLite answers a lone
    // `MIN` of an indexed column from the index, and two aggregates in one query from a scan.
    const NEXT_DUE: &str = "SELECT (SELECT MIN(publish_at) FROM oxleaf_schedules) AS next_publish, \
                            (SELECT MIN(unpublish_at) FROM oxleaf_schedules) AS next_unpublish";
    let row: Option<NextDueRow> = exec
        .uncounted()
        .fetch_optional(NEXT_DUE, Vec::new())
        .await
        .map_err(Error::from)?;
    Ok(
        row.and_then(|row| match (row.next_publish, row.next_unpublish) {
            (Some(publish), Some(unpublish)) => Some(publish.min(unpublish)),
            (publish, unpublish) => publish.or(unpublish),
        }),
    )
}

/// The two earliest times of [`next_due`].
#[derive(FromRow)]
struct NextDueRow {
    next_publish: Option<Timestamp>,
    next_unpublish: Option<Timestamp>,
}

/// The schedules of the localizations `keys` (leaf and site), read through `exec` (the app's
/// connection), batched: one statement per thousand leaves. A localization without a schedule has
/// no entry.
///
/// # Errors
///
/// The errors of the reads.
pub(crate) async fn of_many(
    exec: &Exec<'_>,
    keys: &[(LeafId, &str)],
) -> Result<HashMap<(LeafId, String), Schedule>, Error> {
    let mut leaves: Vec<LeafId> = Vec::new();
    for (leaf, _) in keys {
        if !leaves.contains(leaf) {
            leaves.push(*leaf);
        }
    }
    let mut found = HashMap::new();
    for chunk in leaves.chunks(IDS_PER_STATEMENT) {
        let rows: Vec<ScheduleRow> = exec
            .table(TABLE)?
            .filter(col("leaf_id").is_in(chunk.to_vec()))
            .get()
            .await
            .map_err(query_error)?;
        for row in rows {
            let schedule = stored(row)?;
            if keys
                .iter()
                .any(|(leaf, site)| *leaf == schedule.leaf && *site == schedule.site)
            {
                found.insert((schedule.leaf, schedule.site.clone()), schedule);
            }
        }
    }
    Ok(found)
}

/// A row of the table as stored.
#[derive(FromRow)]
struct ScheduleRow {
    id: i64,
    leaf_id: LeafId,
    site: String,
    publish_at: Option<Timestamp>,
    unpublish_at: Option<Timestamp>,
    scheduled_at: Timestamp,
    actor_kind: String,
    actor_user_id: Option<UserId>,
    actor_token_id: Option<TokenId>,
    actor_name: Option<String>,
    actor_token_name: Option<String>,
}

fn stored(row: ScheduleRow) -> Result<Schedule, Error> {
    let kind = ActorKind::from_wire(&row.actor_kind).ok_or_else(|| {
        internal(&format!(
            "a stored schedule holds the actor kind {:?}",
            row.actor_kind
        ))
    })?;
    let by = match kind {
        // An extension's actor keeps its namespace in the name column, as in the audit log.
        ActorKind::Extension => ActorRef {
            kind,
            user: None,
            name: None,
            token: None,
            token_name: None,
            namespace: row.actor_name,
        },
        _ => ActorRef {
            kind,
            user: row.actor_user_id,
            name: row.actor_name,
            token: row.actor_token_id,
            token_name: row.actor_token_name,
            namespace: None,
        },
    };
    Ok(Schedule {
        id: row.id,
        leaf: row.leaf_id,
        site: row.site,
        publish_at: row.publish_at,
        unpublish_at: row.unpublish_at,
        scheduled_at: row.scheduled_at,
        by,
    })
}

/// The name column of an actor: an extension's namespace, else the name.
fn actor_name(by: &ActorRef) -> Option<&str> {
    match by.kind {
        ActorKind::Extension => by.namespace.as_deref(),
        _ => by.name.as_deref(),
    }
}

/// The error of a failed statement: `Unavailable` for a busy database, else `Internal`.
fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

/// An `internal` error; its cause stays in the message for the log.
fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

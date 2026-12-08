//! The rows of the audit log: appended with the framework's query builder inside the scope of the
//! caller's `Tx`, read as one count and one page on the write connection, decoded through
//! `FromRow`. JSON goes in as a framework JSON value; `details` comes back with sorted keys.
//!
//! This is the only code that names the table besides its migration. The table has no model: a
//! public model would be a read path around `audit.view`.

use laravel::db::{Builder, FromRow, col, values};
use laravel::time::Timestamp;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::{ActorKind, ActorRef, AuditCode, AuditList, AuditTargetDraft, NewAuditEntry};
use crate::action::{Error, ErrorData, ErrorKind, Source};
use crate::clock::truncate_to_millis;
use crate::id::{TokenId, UserId};
use crate::storage::{Exec, StoredJson, Tx, database_error};

/// The audit log's table.
const TABLE: &str = "oxleaf_audit_log";

/// The statement that reads the stored row of the entry whose sequence number is `$1`, every
/// column as the table holds it. Only the test kit runs it, for checks of the storage form itself
/// (`TestDatabase::audit_row`); the log's reads stay `AuditLog::list` and `AuditLog::get`.
#[cfg(feature = "testing")]
pub(crate) const STORED_ROW: &str = "SELECT * FROM oxleaf_audit_log WHERE id = $1";

/// An entry as it is stored: the target without its state.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StoredEntry {
    pub(super) seq: u64,
    pub(super) entry: NewAuditEntry,
}

/// Appends one entry inside the scope of `tx` and returns the sequence number the database
/// assigned. Its time is kept to whole milliseconds, as every stored time is.
pub(super) async fn insert(tx: &mut Tx, entry: &NewAuditEntry) -> Result<u64, Error> {
    if !entry.details.is_object() {
        return Err(internal(
            "the details of an audit entry are not a JSON object",
        ));
    }
    let target = entry.target.as_ref();
    let row = values! {
        at: truncate_to_millis(entry.at),
        actor_kind: entry.actor.kind.as_str(),
        actor_user_id: entry.actor.user,
        actor_token_id: entry.actor.token,
        // An extension's actor keeps its namespace in the name column: it has no name and no
        // identifiers.
        actor_name: match entry.actor.kind {
            ActorKind::Extension => entry.actor.namespace.as_deref(),
            _ => entry.actor.name.as_deref(),
        },
        actor_token_name: entry.actor.token_name.as_deref(),
        source: entry.source.wire(),
        code: entry.code.as_str(),
        action: entry.action.as_str(),
        target_kind: target.map(|target| target.kind.as_str()),
        target_id: target.and_then(|target| target.id),
        target_label: target.map(|target| target.label.as_str()),
        site: entry.site.as_deref(),
        site_group: entry.site_group.as_deref(),
        details: laravel::db::Value::json(&entry.details),
    };
    let id = tx
        .scope(async |tx| -> Result<i64, Error> {
            tx.framework()
                .table(TABLE)?
                .insert_get_id(row, "id")
                .await
                .map_err(query_error)
        })
        .await?;
    seq(id)
}

/// The entries that match a filter whose values were checked (`AuditLog::list`), on `exec`.
pub(super) fn matching(exec: &Exec<'_>, filter: &AuditList) -> Result<Builder, Error> {
    let kind_of = |actor_type| match actor_type {
        super::ActorType::Person => ActorKind::User,
        super::ActorType::Agent => ActorKind::Token,
    };
    Ok(exec
        .table(TABLE)?
        .when_some(filter.actor, |query, actor| {
            query.filter(
                (col("actor_kind").eq(ActorKind::User.as_str()) & col("actor_user_id").eq(actor))
                    | (col("actor_kind").eq(ActorKind::Token.as_str())
                        & col("actor_token_id").eq(actor)),
            )
        })
        .when_some(filter.actor_type, |query, actor_type| {
            query.filter(col("actor_kind").eq(kind_of(actor_type).as_str()))
        })
        .when_some(filter.action.as_ref(), |query, code| {
            query.filter(col("code").eq(code.as_str().to_owned()))
        })
        .when_some(filter.site.as_deref(), |query, site| {
            query.filter(col("site").eq(site))
        })
        .when_some(filter.leaf, |query, leaf| {
            query.filter(
                col("target_kind").eq(super::TargetKind::Leaf.as_str()) & col("target_id").eq(leaf),
            )
        })
        .when_some(filter.from, |query, from| {
            query.filter(col("at").ge(truncate_to_millis(from)))
        })
        .when_some(filter.to, |query, to| {
            query.filter(col("at").lt(truncate_to_millis(to)))
        }))
}

/// The number of entries that match.
pub(super) async fn count(matching: &Builder) -> Result<u64, Error> {
    matching.count().await.map_err(query_error)
}

/// The matching entries newest first (`at` descending, then the sequence number descending),
/// `limit` of them after skipping `offset`.
pub(super) async fn page(
    matching: &Builder,
    limit: u32,
    offset: u64,
) -> Result<Vec<StoredEntry>, Error> {
    let rows: Vec<EntryRow> = matching
        .clone()
        .order_by(col("at").desc())
        .order_by(col("id").desc())
        .limit(u64::from(limit))
        .offset(offset)
        .get()
        .await
        .map_err(query_error)?;
    rows.into_iter().map(stored).collect()
}

/// The entry with the sequence number, if it exists.
pub(super) async fn by_seq(exec: &Exec<'_>, seq: u64) -> Result<Option<StoredEntry>, Error> {
    let Ok(id) = i64::try_from(seq) else {
        return Ok(None);
    };
    let row: Option<EntryRow> = exec
        .table(TABLE)?
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)?;
    row.map(stored).transpose()
}

/// A row of the table as stored.
#[derive(FromRow)]
struct EntryRow {
    id: i64,
    at: Timestamp,
    actor_kind: String,
    actor_user_id: Option<UserId>,
    actor_token_id: Option<TokenId>,
    actor_name: Option<String>,
    actor_token_name: Option<String>,
    source: String,
    code: String,
    action: String,
    target_kind: Option<String>,
    target_id: Option<Uuid>,
    target_label: Option<String>,
    site: Option<String>,
    site_group: Option<String>,
    details: StoredJson,
}

fn seq(id: i64) -> Result<u64, Error> {
    u64::try_from(id).map_err(|_| internal("an audit entry has a negative sequence number"))
}

fn stored(row: EntryRow) -> Result<StoredEntry, Error> {
    let corrupt = |what: &str| internal(&format!("a stored audit entry holds {what}"));
    let kind = ActorKind::from_wire(&row.actor_kind)
        .ok_or_else(|| corrupt(&format!("the actor kind {:?}", row.actor_kind)))?;
    let source = Source::from_wire(&row.source)
        .ok_or_else(|| corrupt(&format!("the source {:?}", row.source)))?;
    let code: AuditCode = row
        .code
        .parse()
        .map_err(|_| corrupt(&format!("the code {:?}", row.code)))?;
    let target = match row.target_kind {
        None => None,
        Some(kind_text) => Some(AuditTargetDraft {
            kind: super::TargetKind::from_wire(&kind_text)
                .ok_or_else(|| corrupt(&format!("the target kind {kind_text:?}")))?,
            id: row.target_id,
            label: row.target_label.unwrap_or_default(),
        }),
    };
    Ok(StoredEntry {
        seq: seq(row.id)?,
        entry: NewAuditEntry {
            at: row.at,
            actor: match kind {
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
            },
            source,
            code,
            action: row.action,
            target,
            site: row.site,
            site_group: row.site_group,
            details: sorted(row.details.0),
        },
    })
}

/// A JSON value with the keys of every object in sorted order: Postgres keeps `jsonb` keys in an
/// order of its own and SQLite keeps the written order, so the sorted form is what both give.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by(|(a, _), (b, _)| a.cmp(b));
            Value::Object(
                members
                    .into_iter()
                    .map(|(key, value)| (key, sorted(value)))
                    .collect::<Map<String, Value>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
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

/// `InvalidInput` with one issue at `pointer`.
pub(super) fn invalid(pointer: &str, code: &str, message: &str) -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        message,
        ErrorData::InvalidInput {
            issues: vec![crate::action::InputIssue {
                pointer: pointer.to_owned(),
                code: code.to_owned(),
                message: message.to_owned(),
            }],
        },
    )
}

/// `NotFound` for an audit entry: the resource `audit_entry`, with the sequence number as its id.
pub(super) fn not_found(seq: u64) -> Error {
    Error::new(
        ErrorKind::NotFound,
        format!("No audit entry has the number {seq}."),
        ErrorData::NotFound {
            resource: "audit_entry".to_owned(),
            id: Some(seq.to_string()),
        },
    )
}

/// The identifiers of the targets of `kind` among the entries, each once.
pub(super) fn target_ids(entries: &[StoredEntry], kind: &super::TargetKind) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = Vec::new();
    for entry in entries {
        if let Some(AuditTargetDraft {
            kind: k,
            id: Some(id),
            ..
        }) = &entry.entry.target
            && k == kind
            && !ids.contains(id)
        {
            ids.push(*id);
        }
    }
    ids
}

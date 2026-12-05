//! The rows of the audit log (docs/spec/editorial-access.md 14.2): written inside the caller's
//! `Tx` through the framework's transaction handle (`Tx::framework`), read on committed state
//! through the [`Reader`](crate::storage::Reader), with the logical types of docs/spec/storage.md
//! 2.2: typed binds and row decoding of the framework, JSON bound as text and cast to `jsonb` on
//! Postgres (`Backend::json_param`).
//!
//! This is the only code that names the table besides its migration (AC-AUDLOG-17).

use laravel::db::{self, FromRow};
use laravel::time::Timestamp;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::{ActorKind, ActorRef, AuditCode, AuditList, AuditTargetDraft, NewAuditEntry};
use crate::action::{Error, ErrorData, ErrorKind, Source};
use crate::id::{TokenId, UserId};
use crate::storage::{Exec, StoredJson, Tx};

/// An entry as it is stored: the target without its state.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StoredEntry {
    pub(super) seq: u64,
    pub(super) entry: NewAuditEntry,
}

/// Appends one entry inside `tx` and returns the sequence number the database assigned.
pub(super) async fn insert(tx: &mut Tx, entry: &NewAuditEntry) -> Result<u64, Error> {
    if !entry.details.is_object() {
        return Err(internal(
            "the details of an audit entry are not a JSON object",
        ));
    }
    let mut exec = tx.framework();
    let sql = format!(
        "INSERT INTO oxleaf_audit_log (at, actor_kind, actor_user_id, actor_token_id, actor_name, \
         actor_token_name, source, code, action, target_kind, target_id, target_label, site, \
         site_group, details) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, {}) RETURNING id",
        exec.backend().json_param(15),
    );
    let target = entry.target.as_ref();
    let rows: Vec<i64> = exec
        .insert_returning(
            &sql,
            vec![
                entry.at.into(),
                entry.actor.kind.as_str().into(),
                entry.actor.user.into(),
                entry.actor.token.into(),
                entry.actor.name.as_deref().into(),
                entry.actor.token_name.as_deref().into(),
                entry.source.wire().into(),
                entry.code.as_str().into(),
                entry.action.as_str().into(),
                target.map(|target| target.kind.as_str()).into(),
                target.and_then(|target| target.id).into(),
                target.map(|target| target.label.as_str()).into(),
                entry.site.as_deref().into(),
                entry.site_group.as_deref().into(),
                entry.details.to_string().into(),
            ],
        )
        .await
        .map_err(Error::from)?;
    let id = rows
        .first()
        .ok_or_else(|| internal("appending an audit entry returned no sequence number"))?;
    seq(*id)
}

/// The `WHERE` clause of a filter with its parameters, numbered from `$1`, over the alias `a`.
pub(super) struct Condition {
    sql: String,
    binds: Vec<db::Value<'static>>,
}

impl Condition {
    /// The condition of a filter whose values were checked (`AuditLog::list`).
    pub(super) fn of(filter: &AuditList) -> Condition {
        let mut parts: Vec<String> = Vec::new();
        let mut binds: Vec<db::Value<'static>> = Vec::new();
        let next = |bind: db::Value<'static>, binds: &mut Vec<db::Value<'static>>| {
            binds.push(bind);
            binds.len()
        };
        if let Some(actor) = filter.actor {
            let user = next(actor.into(), &mut binds);
            let token = next(actor.into(), &mut binds);
            parts.push(format!(
                "((a.actor_kind = 'user' AND a.actor_user_id = ${user}) \
                 OR (a.actor_kind = 'token' AND a.actor_token_id = ${token}))"
            ));
        }
        if let Some(actor_type) = filter.actor_type {
            let kind = match actor_type {
                super::ActorType::Person => ActorKind::User,
                super::ActorType::Agent => ActorKind::Token,
            };
            let n = next(kind.as_str().into(), &mut binds);
            parts.push(format!("a.actor_kind = ${n}"));
        }
        if let Some(code) = filter.action {
            let n = next(code.as_str().into(), &mut binds);
            parts.push(format!("a.code = ${n}"));
        }
        if let Some(site) = &filter.site {
            let n = next(site.clone().into(), &mut binds);
            parts.push(format!("a.site = ${n}"));
        }
        if let Some(leaf) = filter.leaf {
            let n = next(leaf.into(), &mut binds);
            parts.push(format!("a.target_kind = 'leaf' AND a.target_id = ${n}"));
        }
        if let Some(from) = filter.from {
            let n = next(from.into(), &mut binds);
            parts.push(format!("a.at >= ${n}"));
        }
        if let Some(to) = filter.to {
            let n = next(to.into(), &mut binds);
            parts.push(format!("a.at < ${n}"));
        }
        let sql = if parts.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", parts.join(" AND "))
        };
        Condition { sql, binds }
    }
}

/// The number of entries that match.
pub(super) async fn count(exec: &mut Exec<'_>, condition: &Condition) -> Result<u64, Error> {
    let sql = format!(
        "SELECT COUNT(*) AS total FROM oxleaf_audit_log a{}",
        condition.sql
    );
    let total = exec
        .fetch_optional::<i64>(&sql, condition.binds.clone())
        .await
        .map_err(Error::from)?;
    match total {
        Some(total) => u64::try_from(total)
            .map_err(|_| internal("the audit log counted a negative number of entries")),
        None => Ok(0),
    }
}

/// The matching entries newest first (`at` descending, then the sequence number descending),
/// `limit` of them after skipping `offset`.
pub(super) async fn page(
    exec: &mut Exec<'_>,
    condition: &Condition,
    limit: u32,
    offset: u64,
) -> Result<Vec<StoredEntry>, Error> {
    let mut binds = condition.binds.clone();
    binds.push(i64::from(limit).into());
    let limit_param = binds.len();
    binds.push(i64::try_from(offset).unwrap_or(i64::MAX).into());
    let offset_param = binds.len();
    let sql = format!(
        "SELECT {COLUMNS} FROM oxleaf_audit_log a{} ORDER BY a.at DESC, a.id DESC \
         LIMIT ${limit_param} OFFSET ${offset_param}",
        condition.sql,
    );
    let rows: Vec<EntryRow> = exec.fetch_all(&sql, binds).await.map_err(Error::from)?;
    rows.into_iter().map(stored).collect()
}

/// The entry with the sequence number, if it exists.
pub(super) async fn by_seq(exec: &mut Exec<'_>, seq: u64) -> Result<Option<StoredEntry>, Error> {
    let Ok(id) = i64::try_from(seq) else {
        return Ok(None);
    };
    let sql = format!("SELECT {COLUMNS} FROM oxleaf_audit_log a WHERE a.id = $1");
    let row: Option<EntryRow> = exec
        .fetch_optional(&sql, vec![id.into()])
        .await
        .map_err(Error::from)?;
    row.map(stored).transpose()
}

/// The columns of an entry.
const COLUMNS: &str = "a.id, a.at, a.actor_kind, a.actor_user_id, a.actor_token_id, \
     a.actor_name, a.actor_token_name, a.source, a.code, a.action, a.target_kind, a.target_id, \
     a.target_label, a.site, a.site_group, a.details";

/// A row of [`COLUMNS`] as stored.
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
            actor: ActorRef {
                kind,
                user: row.actor_user_id,
                name: row.actor_name,
                token: row.actor_token_id,
                token_name: row.actor_token_name,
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

/// An `internal` error; its cause stays in the message for the log (docs/spec/actions.md 4.2).
fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

/// `InvalidInput` with one issue at `pointer` (docs/spec/actions.md 4.2).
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

/// `NotFound` for an audit entry. actions.md 4.2 lists no resource name for it; the entry's own
/// name is used: `audit_entry`, with the sequence number as its id.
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
pub(super) fn target_ids(entries: &[StoredEntry], kind: super::TargetKind) -> Vec<Uuid> {
    let mut ids: Vec<Uuid> = Vec::new();
    for entry in entries {
        if let Some(AuditTargetDraft {
            kind: k,
            id: Some(id),
            ..
        }) = &entry.entry.target
            && *k == kind
            && !ids.contains(id)
        {
            ids.push(*id);
        }
    }
    ids
}

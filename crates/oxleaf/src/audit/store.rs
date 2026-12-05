//! The rows of the audit log (docs/spec/editorial-access.md 14.2): written inside the caller's
//! `Tx` through the framework's transaction handle (`Tx::framework`), read on committed state
//! through the [`Reader`](crate::storage::Reader), with the logical types of docs/spec/storage.md
//! 2.2: times bound as their fixed-width text, JSON as text, every SQL form that differs per
//! database from `Backend`.
//!
//! This is the only code that names the table besides its migration (AC-AUDLOG-17).

use serde_json::{Map, Value};
use uuid::Uuid;

use super::{ActorKind, ActorRef, AuditCode, AuditList, AuditTargetDraft, NewAuditEntry};
use crate::action::{Error, ErrorData, ErrorKind, Source};
use crate::id::{TokenId, UserId};
use crate::storage::{Backend, Bind, Exec, Row, Tx};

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
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_audit_log (at, actor_kind, actor_user_id, actor_token_id, actor_name, \
         actor_token_name, source, code, action, target_kind, target_id, target_label, site, \
         site_group, details) \
         VALUES ({}, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, {}) RETURNING id",
        b.time_param(1),
        b.json_param(15),
    );
    let target = entry.target.as_ref();
    let rows = exec
        .fetch_all(
            &sql,
            vec![
                Bind::Time(Some(entry.at)),
                Bind::from(entry.actor.kind.as_str()),
                Bind::Uuid(entry.actor.user.map(|user| user.as_uuid())),
                Bind::Uuid(entry.actor.token.map(|token| token.as_uuid())),
                Bind::from(entry.actor.name.clone()),
                Bind::from(entry.actor.token_name.clone()),
                Bind::from(entry.source.wire()),
                Bind::from(entry.code.as_str()),
                Bind::from(entry.action.as_str()),
                Bind::Text(target.map(|target| target.kind.as_str().to_owned())),
                Bind::Uuid(target.and_then(|target| target.id)),
                Bind::Text(target.map(|target| target.label.clone())),
                Bind::from(entry.site.clone()),
                Bind::from(entry.site_group.clone()),
                Bind::Json(Some(entry.details.to_string())),
            ],
        )
        .await
        .map_err(Error::from)?;
    let row = rows
        .first()
        .ok_or_else(|| internal("appending an audit entry returned no sequence number"))?;
    seq(row)
}

/// The `WHERE` clause of a filter with its parameters, numbered from `$1`, over the alias `a`.
pub(super) struct Condition {
    sql: String,
    binds: Vec<Bind>,
}

impl Condition {
    /// The condition of a filter whose values were checked (`AuditLog::list`).
    pub(super) fn of(filter: &AuditList, b: Backend) -> Condition {
        let mut parts: Vec<String> = Vec::new();
        let mut binds: Vec<Bind> = Vec::new();
        let next = |bind: Bind, binds: &mut Vec<Bind>| {
            binds.push(bind);
            binds.len()
        };
        if let Some(actor) = filter.actor {
            let user = next(Bind::Uuid(Some(actor)), &mut binds);
            let token = next(Bind::Uuid(Some(actor)), &mut binds);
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
            let n = next(Bind::from(kind.as_str()), &mut binds);
            parts.push(format!("a.actor_kind = ${n}"));
        }
        if let Some(code) = filter.action {
            let n = next(Bind::from(code.as_str()), &mut binds);
            parts.push(format!("a.code = ${n}"));
        }
        if let Some(site) = &filter.site {
            let n = next(Bind::from(site.as_str()), &mut binds);
            parts.push(format!("a.site = ${n}"));
        }
        if let Some(leaf) = filter.leaf {
            let n = next(Bind::Uuid(Some(leaf.as_uuid())), &mut binds);
            parts.push(format!("a.target_kind = 'leaf' AND a.target_id = ${n}"));
        }
        if let Some(from) = filter.from {
            let n = next(Bind::Time(Some(from)), &mut binds);
            parts.push(format!("a.at >= {}", b.time_param(n)));
        }
        if let Some(to) = filter.to {
            let n = next(Bind::Time(Some(to)), &mut binds);
            parts.push(format!("a.at < {}", b.time_param(n)));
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
    let row = exec
        .fetch_optional(&sql, condition.binds.clone())
        .await
        .map_err(Error::from)?;
    match row {
        Some(row) => u64::try_from(row.int("total").map_err(Error::from)?)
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
    let b = exec.backend();
    let mut binds = condition.binds.clone();
    binds.push(Bind::from(i64::from(limit)));
    let limit_param = binds.len();
    binds.push(Bind::from(i64::try_from(offset).unwrap_or(i64::MAX)));
    let offset_param = binds.len();
    let sql = format!(
        "SELECT {} FROM oxleaf_audit_log a{} ORDER BY a.at DESC, a.id DESC \
         LIMIT ${limit_param} OFFSET ${offset_param}",
        columns(b),
        condition.sql,
    );
    let rows = exec.fetch_all(&sql, binds).await.map_err(Error::from)?;
    rows.iter().map(stored).collect()
}

/// The entry with the sequence number, if it exists.
pub(super) async fn by_seq(exec: &mut Exec<'_>, seq: u64) -> Result<Option<StoredEntry>, Error> {
    let Ok(id) = i64::try_from(seq) else {
        return Ok(None);
    };
    let sql = format!(
        "SELECT {} FROM oxleaf_audit_log a WHERE a.id = $1",
        columns(exec.backend())
    );
    let row = exec
        .fetch_optional(&sql, vec![Bind::from(id)])
        .await
        .map_err(Error::from)?;
    row.as_ref().map(stored).transpose()
}

/// The columns of an entry, times and JSON read back as text.
fn columns(b: Backend) -> String {
    format!(
        "a.id, {}, a.actor_kind, a.actor_user_id, a.actor_token_id, a.actor_name, \
         a.actor_token_name, a.source, a.code, a.action, a.target_kind, a.target_id, \
         a.target_label, a.site, a.site_group, {}",
        b.time_column("a.at"),
        b.json_column("a.details"),
    )
}

fn seq(row: &Row) -> Result<u64, Error> {
    u64::try_from(row.int("id").map_err(Error::from)?)
        .map_err(|_| internal("an audit entry has a negative sequence number"))
}

fn stored(row: &Row) -> Result<StoredEntry, Error> {
    let corrupt = |what: &str| internal(&format!("a stored audit entry holds {what}"));
    let actor_kind = row.text("actor_kind").map_err(Error::from)?;
    let kind = ActorKind::from_wire(&actor_kind)
        .ok_or_else(|| corrupt(&format!("the actor kind {actor_kind:?}")))?;
    let user = row
        .opt_uuid("actor_user_id")
        .map_err(Error::from)?
        .map(|id| UserId::from_uuid(id).map_err(|_| corrupt("the nil UUID as a user")))
        .transpose()?;
    let token = row
        .opt_uuid("actor_token_id")
        .map_err(Error::from)?
        .map(|id| TokenId::from_uuid(id).map_err(|_| corrupt("the nil UUID as a token")))
        .transpose()?;
    let source_text = row.text("source").map_err(Error::from)?;
    let source = Source::from_wire(&source_text)
        .ok_or_else(|| corrupt(&format!("the source {source_text:?}")))?;
    let code_text = row.text("code").map_err(Error::from)?;
    let code: AuditCode = code_text
        .parse()
        .map_err(|_| corrupt(&format!("the code {code_text:?}")))?;
    let target = match row.opt_text("target_kind").map_err(Error::from)? {
        None => None,
        Some(kind_text) => Some(AuditTargetDraft {
            kind: super::TargetKind::from_wire(&kind_text)
                .ok_or_else(|| corrupt(&format!("the target kind {kind_text:?}")))?,
            id: row.opt_uuid("target_id").map_err(Error::from)?,
            label: row
                .opt_text("target_label")
                .map_err(Error::from)?
                .unwrap_or_default(),
        }),
    };
    Ok(StoredEntry {
        seq: seq(row)?,
        entry: NewAuditEntry {
            at: row.time("at").map_err(Error::from)?,
            actor: ActorRef {
                kind,
                user,
                name: row.opt_text("actor_name").map_err(Error::from)?,
                token,
                token_name: row.opt_text("actor_token_name").map_err(Error::from)?,
            },
            source,
            code,
            action: row.text("action").map_err(Error::from)?,
            target,
            site: row.opt_text("site").map_err(Error::from)?,
            site_group: row.opt_text("site_group").map_err(Error::from)?,
            details: sorted(row.json("details").map_err(Error::from)?),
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

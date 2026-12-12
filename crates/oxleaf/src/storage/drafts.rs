//! Writing documents: the working draft with its atomic version check, the live version and the
//! scheduled snapshot.
//!
//! Statement budgets: a write of one working draft is one conditional update of the localization
//! row, one update of the `draft` copy and one update of the search documents' time, plus the
//! title, digest and derived rows when they changed and the placeholders when the display title
//! changed; a publish is one read, one upsert of the `live` copy, one update of the localization
//! row (and one delete of the scheduled snapshot it was made from), plus the derived rows when they
//! changed.

use std::collections::HashMap;

use super::derived::{self, Derived, Previous};
use laravel::db::{FromRow, Value};

use super::exec::Exec;
use super::rows::{self, DocJoin, StampColumns, read_rows, status_case};
use super::tree::refresh_placeholders;
use super::{Document, DraftWrite, PublishFrom, Stamp, StorageError, Version};
use crate::id::LeafId;

/// One checked draft write, ready to go.
struct Planned {
    site: String,
    write: DraftWrite,
    envelope: String,
    bytes: usize,
    hash: String,
    /// The version the write produces, when the leaf's rows were read first (several sites).
    version: Option<i64>,
}

/// `write_draft` (one site) and `write_drafts` (several sites of one leaf).
///
/// One site: the conditional update of the localization row is the first statement; it returns what
/// the rest of the write needs (the content type, the stored title and digest), and only when it
/// updates nothing are the leaf's rows read to say why. So a save whose title, index values,
/// references and search text are unchanged costs three statements: the update, the `draft` copy
/// and the search documents' time.
///
/// Several sites: every site is checked, in ascending site handle order, against the leaf's rows
/// locked in that order before any is written, so the first failing site's error is returned and no
/// site is written.
pub(crate) async fn write(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    mut writes: Vec<(String, DraftWrite)>,
) -> Result<Vec<(String, Version)>, StorageError> {
    let shared = exec.shared();
    writes.sort_by(|a, b| a.0.cmp(&b.0));

    let mut planned: Vec<Planned> = Vec::with_capacity(writes.len());
    let mut rows = if writes.len() > 1 {
        let rows = read_rows(exec, leaf, None, true).await?;
        // Check every site first; nothing is written yet.
        let mut versions: HashMap<String, (i64, Stamp)> = HashMap::new();
        for (site, write) in writes {
            let prepared = write.document.prepare()?;
            let row = rows::pick(shared, leaf, &site, &rows)?;
            let current = versions
                .get(&site)
                .map_or(row.version, |(version, _)| *version);
            if let Some(expected) = write.expected
                && i64::try_from(expected.get()).ok() != Some(current)
            {
                return Err(match versions.get(&site) {
                    // The same site twice in one call: the earlier write produced `current`.
                    Some((_, stamp)) => StorageError::Stale {
                        current: u64::try_from(current)
                            .ok()
                            .and_then(Version::new)
                            .unwrap_or(Version::FIRST),
                        actor: stamp.actor,
                        names: stamp.names.clone(),
                        at: super::time::truncate(stamp.at),
                    },
                    None => rows::stale(row),
                });
            }
            versions.insert(site.clone(), (current + 1, write.stamp.clone()));
            planned.push(Planned {
                site,
                write,
                envelope: prepared.envelope,
                bytes: prepared.bytes,
                hash: prepared.hash,
                version: Some(current + 1),
            });
        }
        Some(rows)
    } else {
        for (site, write) in writes {
            let prepared = write.document.prepare()?;
            // A site the registry does not know belongs to no leaf's group.
            if shared.sites.group_of(&site).is_none() {
                return Err(StorageError::NotFound {
                    leaf: Some(leaf),
                    site: Some(site),
                });
            }
            planned.push(Planned {
                site,
                write,
                envelope: prepared.envelope,
                bytes: prepared.bytes,
                hash: prepared.hash,
                version: None,
            });
        }
        None
    };

    let mut result = Vec::with_capacity(planned.len());
    let mut titles_changed = false;
    for plan in planned {
        let site = plan.site.clone();
        let written = write_one(exec, leaf, plan).await?;
        titles_changed |= written.title_changed;
        if let Some(rows) = rows.as_mut()
            && let Some(row) = rows.iter_mut().find(|row| row.site == site)
        {
            row.title.clone_from(&written.title);
            row.version = written.version;
        }
        let version = u64::try_from(written.version)
            .ok()
            .and_then(Version::new)
            .ok_or_else(|| StorageError::Database {
                message: "a working draft got the version 0".to_owned(),
            })?;
        result.push((site, version));
    }

    // A new title on the fallback site is the display title of the placeholders.
    if titles_changed {
        let rows = match rows {
            Some(rows) => rows,
            None => read_rows(exec, leaf, None, false).await?,
        };
        if let Some(first) = rows.first() {
            let group = first.site_group.clone();
            refresh_placeholders(exec, shared, leaf, &group, &rows).await?;
        }
    }
    Ok(result)
}

/// What one draft write produced.
struct Written {
    version: i64,
    title: String,
    title_changed: bool,
}

/// What the conditional update of a working draft returns.
#[derive(FromRow)]
struct Updated {
    version: i64,
    content_type: String,
    title: String,
    draft_derived: Option<String>,
}

/// Writes one working draft: the conditional update of the localization row, its title and
/// digest when they changed, the `draft` copy and the derived rows.
async fn write_one(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    plan: Planned,
) -> Result<Written, StorageError> {
    let shared = exec.shared();
    let backend = exec.backend();
    let stamp = StampColumns::of(&plan.write.stamp);
    let group = shared
        .sites
        .group_of(&plan.site)
        .map(|group| group.handle().to_owned())
        .unwrap_or_default();
    let mut binds: Vec<Value<'_>> = vec![
        leaf.into(),
        plan.site.as_str().into(),
        plan.hash.as_str().into(),
        group.into(),
        stamp.at.into(),
        stamp.kind.into(),
        stamp.id.into(),
        stamp.user.into(),
        stamp.name.into(),
        stamp.token_name.into(),
    ];
    let checked = match (plan.write.expected, plan.version) {
        (Some(_), Some(version)) => {
            binds.push((version - 1).into());
            " AND version = $11"
        }
        (Some(expected), None) => {
            binds.push(i64::try_from(expected.get()).unwrap_or(i64::MAX).into());
            " AND version = $11"
        }
        (None, _) => "",
    };
    let sql = format!(
        "UPDATE oxleaf_localizations SET version = version + 1, draft_hash = $3, \
         draft_updated_at = $5, draft_actor_kind = $6, draft_actor_id = $7, \
         draft_actor_user_id = $8, draft_actor_name = $9, draft_actor_token_name = $10, \
         status = {} \
         WHERE leaf_id = $1 AND site = $2 AND site_group = $4 AND state <> 'absent' \
         AND NOT trashed{checked} \
         RETURNING version, content_type, title, draft_derived",
        status_case("reachable", "$3", "live_hash", "scheduled_hash"),
    );
    let updated: Option<Updated> = exec.update_returning(&sql, binds).await?.into_iter().next();
    let Some(Updated {
        version,
        content_type,
        title: stored_title,
        draft_derived: stored_digest,
    }) = updated
    else {
        let fresh = read_rows(exec, leaf, None, false).await?;
        let row = rows::pick(shared, leaf, &plan.site, &fresh)?;
        return Err(rows::stale(row));
    };
    let (title, title_key) = rows::title_of(shared, &content_type, &plan.write.document.fields);
    let derived = Derived::of_draft(shared, &content_type, &plan.write.document, &title);
    let title_changed = title != stored_title;
    if title_changed || stored_digest.as_deref() != Some(derived.digest()) {
        exec.execute(
            "UPDATE oxleaf_localizations SET title = $3, title_key = $4, draft_derived = $5 \
             WHERE leaf_id = $1 AND site = $2",
            vec![
                leaf.into(),
                plan.site.as_str().into(),
                title.as_str().into(),
                title_key.into(),
                derived.digest().into(),
            ],
        )
        .await?;
    }
    exec.execute(
        &format!(
            "UPDATE oxleaf_documents SET body = {}, hash = $4, bytes = $5, written_at = $6, \
             revision = NULL WHERE leaf_id = $1 AND site = $2 AND variant = 'draft'",
            backend.json_param(3),
        ),
        vec![
            leaf.into(),
            plan.site.as_str().into(),
            plan.envelope.into(),
            plan.hash.into(),
            plan.bytes.into(),
            stamp.at.into(),
        ],
    )
    .await?;
    derived::draft_written(
        exec,
        leaf,
        &plan.site,
        &derived,
        Previous::stored(stored_digest.as_deref()),
        stamp.at,
        title_changed,
    )
    .await?;
    Ok(Written {
        version,
        title,
        title_changed,
    })
}

/// `lock_drafts`: the row locks of the leaf's localization rows in ascending site handle order on
/// Postgres; on SQLite, where the transaction is the one writer, only the leaf's existence.
pub(crate) async fn lock(exec: &mut Exec<'_>, leaf: LeafId) -> Result<(), StorageError> {
    let lock = exec.backend().for_update_of("oxleaf_localizations");
    let found = if lock.is_empty() {
        exec.fetch_optional::<i64>(
            "SELECT 1 FROM oxleaf_leaves WHERE id = $1",
            vec![leaf.into()],
        )
        .await?
        .is_some()
    } else {
        !exec
            .fetch_all::<String>(
                &format!(
                    "SELECT site FROM oxleaf_localizations WHERE leaf_id = $1 ORDER BY site{lock}"
                ),
                vec![leaf.into()],
            )
            .await?
            .is_empty()
    };
    if found {
        Ok(())
    } else {
        Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: None,
        })
    }
}

/// `check_version`: `Ok` when `expected` is the current version of the working draft, else the
/// error that says why not. Writes nothing.
pub(crate) async fn check_version(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    expected: Version,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let rows = read_rows(exec, leaf, None, false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    if i64::try_from(expected.get()).ok() == Some(row.version) {
        Ok(())
    } else {
        Err(rows::stale(row))
    }
}

/// Copies the working draft or the scheduled snapshot to the live version, with its revision
/// pointer; `Scheduled` also deletes the snapshot.
pub(crate) async fn publish(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    from: PublishFrom,
    stamp: Stamp,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let variant = match from {
        PublishFrom::Draft => "draft",
        PublishFrom::Scheduled => "scheduled",
    };
    let doc = DocJoin {
        site,
        variant,
        body: true,
    };
    let rows = read_rows(exec, leaf, Some(doc), false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    let (Some(hash), Some(body)) = (row.doc_hash.clone(), row.doc_body.clone()) else {
        return Err(match from {
            PublishFrom::Scheduled => StorageError::NoScheduledSnapshot {
                leaf,
                site: site.to_owned(),
            },
            PublishFrom::Draft => StorageError::Database {
                message: "a localization has no working draft".to_owned(),
            },
        });
    };
    let (document, title, title_key) = rows::title_of_envelope(shared, &row.content_type, body)?;
    let live_derived = row.live_derived.clone();
    let derived = Derived::of_live(shared, &row.content_type, &document);
    let at = StampColumns::of(&stamp).at;

    exec.execute(
        "INSERT INTO oxleaf_documents (leaf_id, site, variant, body, hash, bytes, written_at, \
         revision) \
         SELECT leaf_id, site, 'live', body, hash, bytes, $4, revision FROM oxleaf_documents \
         WHERE leaf_id = $1 AND site = $2 AND variant = $3 \
         ON CONFLICT (leaf_id, site, variant) DO UPDATE SET body = excluded.body, \
         hash = excluded.hash, bytes = excluded.bytes, written_at = excluded.written_at, \
         revision = excluded.revision",
        vec![leaf.into(), site.into(), variant.into(), at.into()],
    )
    .await?;
    let scheduled = match from {
        PublishFrom::Draft => "scheduled_hash",
        PublishFrom::Scheduled => {
            exec.execute(
                "DELETE FROM oxleaf_documents WHERE leaf_id = $1 AND site = $2 \
                 AND variant = 'scheduled'",
                vec![leaf.into(), site.into()],
            )
            .await?;
            "NULL"
        }
    };
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET live_hash = $3, live_title = $4, \
             live_title_key = $5, published_at = $6, scheduled_hash = {scheduled}, \
             live_derived = $7, status = {} \
             WHERE leaf_id = $1 AND site = $2",
            status_case("reachable", "draft_hash", "$3", scheduled),
        ),
        vec![
            leaf.into(),
            site.into(),
            hash.into(),
            title.into(),
            title_key.into(),
            at.into(),
            derived.digest().into(),
        ],
    )
    .await?;
    derived::live_written(
        exec,
        leaf,
        site,
        &derived,
        Previous::stored(live_derived.as_deref()),
    )
    .await
}

/// Deletes the live version and its derived rows; without a live version it does nothing.
pub(crate) async fn unpublish(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    stamp: Stamp,
) -> Result<(), StorageError> {
    let _ = stamp;
    let shared = exec.shared();
    let rows = read_rows(exec, leaf, None, false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    if row.live_hash.is_none() {
        return Ok(());
    }
    let live_derived = row.live_derived.clone();
    exec.execute(
        "DELETE FROM oxleaf_documents WHERE leaf_id = $1 AND site = $2 AND variant = 'live'",
        vec![leaf.into(), site.into()],
    )
    .await?;
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET live_hash = NULL, live_title = NULL, \
             live_title_key = NULL, published_at = NULL, live_derived = NULL, status = {} \
             WHERE leaf_id = $1 AND site = $2",
            status_case("reachable", "draft_hash", "NULL", "scheduled_hash"),
        ),
        vec![leaf.into(), site.into()],
    )
    .await?;
    derived::live_removed(exec, leaf, site, Previous::stored(live_derived.as_deref())).await
}

/// Copies the working draft, with its revision pointer, to the scheduled snapshot.
pub(crate) async fn snapshot_scheduled(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    stamp: Stamp,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let rows = read_rows(exec, leaf, None, false).await?;
    rows::pick(shared, leaf, site, &rows)?;
    let at = StampColumns::of(&stamp).at;
    exec.execute(
        "INSERT INTO oxleaf_documents (leaf_id, site, variant, body, hash, bytes, written_at, \
         revision) \
         SELECT leaf_id, site, 'scheduled', body, hash, bytes, $3, revision \
         FROM oxleaf_documents WHERE leaf_id = $1 AND site = $2 AND variant = 'draft' \
         ON CONFLICT (leaf_id, site, variant) DO UPDATE SET body = excluded.body, \
         hash = excluded.hash, bytes = excluded.bytes, written_at = excluded.written_at, \
         revision = excluded.revision",
        vec![leaf.into(), site.into(), at.into()],
    )
    .await?;
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET scheduled_hash = draft_hash, status = {} \
             WHERE leaf_id = $1 AND site = $2",
            status_case("reachable", "draft_hash", "live_hash", "draft_hash"),
        ),
        vec![leaf.into(), site.into()],
    )
    .await?;
    Ok(())
}

/// The document of the scheduled snapshot of (`leaf`, `site`), or `None` without one.
pub(crate) async fn scheduled_snapshot(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Option<Document>, StorageError> {
    let shared = exec.shared();
    let doc = DocJoin {
        site,
        variant: "scheduled",
        body: true,
    };
    let rows = read_rows(exec, leaf, Some(doc), false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    let Some(body) = row.doc_body.clone() else {
        return Ok(None);
    };
    Ok(Some(Document::from_value(body)?))
}

/// Deletes the scheduled snapshot; returns whether there was one.
pub(crate) async fn clear_scheduled(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<bool, StorageError> {
    let shared = exec.shared();
    let rows = read_rows(exec, leaf, None, false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    if row.scheduled_hash.is_none() {
        return Ok(false);
    }
    exec.execute(
        "DELETE FROM oxleaf_documents WHERE leaf_id = $1 AND site = $2 AND variant = 'scheduled'",
        vec![leaf.into(), site.into()],
    )
    .await?;
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET scheduled_hash = NULL, status = {} \
             WHERE leaf_id = $1 AND site = $2",
            status_case("reachable", "draft_hash", "live_hash", "NULL"),
        ),
        vec![leaf.into(), site.into()],
    )
    .await?;
    Ok(true)
}

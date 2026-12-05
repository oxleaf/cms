//! Revisions (docs/spec/storage.md 7.4): full copies of a stored document, numbered per leaf per
//! site from 1 without gaps, and the revision pointers of the three stored copies.
//!
//! `append_revision` takes its number on the localization row in the same statement that stores
//! it (`last_revision + 1`), so numbers have no gaps under concurrent writers either; with the
//! copy and the pointer it costs three statements (13.2), four for a scheduled snapshot, whose
//! title is read from its document.

use laravel::db::FromRow;

use super::document::canonical_json;
use super::exec::Exec;
use super::rows::{self, DocJoin, StampColumns, read_rows};
use super::{DocKind, NewRevision, Stamp, StorageError};
use crate::id::{LeafId, RevisionId};

/// The `variant` of the stored copy a revision is made from, or `InvalidDocument` for
/// `DocKind::Revision`.
fn copy_variant(kind: DocKind) -> Result<&'static str, StorageError> {
    kind.variant().ok_or_else(|| StorageError::InvalidDocument {
        reason: "a revision copies the working draft, the live version or the scheduled \
                 snapshot, not another revision"
            .to_owned(),
    })
}

/// The title of the scheduled snapshot of (`leaf`, `site`), read from its document, after the
/// checks of a write; `NotFound` when there is no snapshot.
async fn scheduled_title(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<String, StorageError> {
    let shared = exec.shared();
    let doc = DocJoin {
        site,
        variant: "scheduled",
        body: true,
    };
    let rows = read_rows(exec, leaf, Some(doc), false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    let Some(body) = row.doc_body.clone() else {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: Some(site.to_owned()),
        });
    };
    Ok(rows::title_of_envelope(shared, &row.content_type, body)?.1)
}

/// The number a revision took, with the titles of the localization.
#[derive(FromRow)]
struct Taken {
    last_revision: u32,
    title: String,
    live_title: Option<String>,
}

pub(crate) async fn append_revision(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    new: NewRevision,
) -> Result<u32, StorageError> {
    let variant = copy_variant(new.from)?;
    let shared = exec.shared();
    let scheduled = match new.from {
        DocKind::Scheduled => Some(scheduled_title(exec, leaf, site).await?),
        DocKind::Draft | DocKind::Live | DocKind::Revision => None,
    };

    // The number, taken and stored in one statement, only when the copy exists.
    let taken: Option<Taken> = exec
        .update_returning(
            "UPDATE oxleaf_localizations SET last_revision = last_revision + 1 \
             WHERE leaf_id = $1 AND site = $2 AND state <> 'absent' AND NOT trashed \
             AND EXISTS (SELECT 1 FROM oxleaf_documents d \
             WHERE d.leaf_id = $1 AND d.site = $2 AND d.variant = $3) \
             RETURNING last_revision, title, live_title",
            vec![leaf.into(), site.into(), variant.into()],
        )
        .await?
        .into_iter()
        .next();
    let Some(taken) = taken else {
        let rows = read_rows(exec, leaf, None, false).await?;
        rows::pick(shared, leaf, site, &rows)?;
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: Some(site.to_owned()),
        });
    };
    let number = taken.last_revision;
    let title = match (new.from, scheduled) {
        (_, Some(title)) => title,
        (DocKind::Live, None) => taken.live_title.unwrap_or_default(),
        _ => taken.title,
    };

    let stamp = StampColumns::of(&new.stamp);
    let backend = exec.backend();
    exec.execute(
        &format!(
            "INSERT INTO oxleaf_revisions (id, leaf_id, site, number, event, actor_kind, \
             actor_id, source, created_at, body, hash, bytes, title, details, autosave_run, \
             actor_user_id, actor_name, actor_token_name) \
             SELECT $1, d.leaf_id, d.site, $4, $5, $6, $7, $8, $9, d.body, d.hash, d.bytes, $10, \
             {}, $12, $13, $14, $15 FROM oxleaf_documents d \
             WHERE d.leaf_id = $2 AND d.site = $3 AND d.variant = $16",
            backend.json_param(11),
        ),
        vec![
            new.id.into(),
            leaf.into(),
            site.into(),
            number.into(),
            new.event.into(),
            stamp.kind.into(),
            stamp.id.into(),
            new.stamp.source.as_str().into(),
            stamp.at.into(),
            title.into(),
            new.details.as_ref().map(canonical_json).into(),
            new.autosave_run.into(),
            stamp.user.into(),
            stamp.name.into(),
            stamp.token_name.into(),
            variant.into(),
        ],
    )
    .await?;
    exec.execute(
        "UPDATE oxleaf_documents SET revision = $4 WHERE leaf_id = $1 AND site = $2 AND variant = $3",
        vec![leaf.into(), site.into(), variant.into(), number.into()],
    )
    .await?;
    Ok(number)
}

pub(crate) async fn replace_revision(
    exec: &mut Exec<'_>,
    id: RevisionId,
    from: DocKind,
    stamp: Stamp,
) -> Result<(), StorageError> {
    let variant = copy_variant(from)?;
    let shared = exec.shared();
    let Some((leaf, site)) = exec
        .fetch_optional::<(LeafId, String)>(
            "SELECT leaf_id, site FROM oxleaf_revisions WHERE id = $1",
            vec![id.into()],
        )
        .await?
    else {
        return Err(StorageError::NotFound {
            leaf: None,
            site: None,
        });
    };
    let doc = DocJoin {
        site: &site,
        variant,
        body: from == DocKind::Scheduled,
    };
    let rows = read_rows(exec, leaf, Some(doc), false).await?;
    let row = rows::pick(shared, leaf, &site, &rows)?;
    if row.doc_hash.is_none() {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: Some(site),
        });
    }
    let title = match (from, row.doc_body.clone()) {
        (DocKind::Scheduled, Some(body)) => {
            rows::title_of_envelope(shared, &row.content_type, body)?.1
        }
        (DocKind::Live, _) => row.live_title.clone().unwrap_or_default(),
        _ => row.title.clone(),
    };
    let at = StampColumns::of(&stamp).at;
    exec.execute(
        "UPDATE oxleaf_revisions SET body = d.body, hash = d.hash, bytes = d.bytes, \
         title = $2, created_at = $3 FROM oxleaf_documents d \
         WHERE oxleaf_revisions.id = $1 AND d.leaf_id = oxleaf_revisions.leaf_id \
         AND d.site = oxleaf_revisions.site AND d.variant = $4",
        vec![id.into(), title.into(), at.into(), variant.into()],
    )
    .await?;
    Ok(())
}

pub(crate) async fn set_revision_pointer(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    copy: DocKind,
    number: Option<u32>,
) -> Result<(), StorageError> {
    let variant = copy_variant(copy)?;
    let shared = exec.shared();
    let doc = DocJoin {
        site,
        variant,
        body: false,
    };
    let rows = read_rows(exec, leaf, Some(doc), false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    if row.doc_hash.is_none() {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: Some(site.to_owned()),
        });
    }
    exec.execute(
        "UPDATE oxleaf_documents SET revision = $4 WHERE leaf_id = $1 AND site = $2 AND variant = $3",
        vec![leaf.into(), site.into(), variant.into(), number.into()],
    )
    .await?;
    Ok(())
}

//! The rows of `oxleaf_redirects`: how the module reads and writes them with the framework's query
//! builder, inside an action's `Tx` scope or through the storage reader. Every read asks for the
//! write connection, as every builder read of the crate does. No other module names the table.

use std::collections::HashSet;

use laravel::db::{FromRow, col, values};
use laravel::time::Timestamp;
use uuid::Uuid;

use super::{Redirect, RedirectOrigin, RedirectStatus, RedirectTarget};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::id::{LeafId, RedirectId};
use crate::storage::{Exec, database_error};

/// The table.
pub(crate) const REDIRECTS: &str = "oxleaf_redirects";

/// A row of `oxleaf_redirects`.
#[derive(Clone, Debug, FromRow)]
struct RedirectRow {
    id: RedirectId,
    site: String,
    from_path: String,
    target_leaf_id: Option<LeafId>,
    target_url: Option<String>,
    status_code: i64,
    origin: String,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl RedirectRow {
    /// The redirect of the row; a row that breaks the table's rules is an `Internal` error.
    fn redirect(self) -> Result<Redirect, Error> {
        let broken = |what: &str| {
            Error::new(
                ErrorKind::Internal,
                format!("the redirect {} has {what}", self.id),
                ErrorData::None,
            )
        };
        let to = match (self.target_leaf_id, &self.target_url) {
            (Some(leaf), None) => RedirectTarget::Leaf(leaf),
            (None, Some(url)) => RedirectTarget::Url(url.clone()),
            _ => return Err(broken("not exactly one target")),
        };
        let status = RedirectStatus::from_code(self.status_code)
            .ok_or_else(|| broken("an unknown status code"))?;
        let origin =
            RedirectOrigin::from_stored(&self.origin).ok_or_else(|| broken("an unknown origin"))?;
        Ok(Redirect {
            id: self.id,
            site: self.site,
            from: self.from_path,
            to,
            status,
            origin,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

/// The redirects of rows, in their order.
fn redirects(rows: Vec<RedirectRow>) -> Result<Vec<Redirect>, Error> {
    rows.into_iter().map(RedirectRow::redirect).collect()
}

/// The target columns of a target: the leaf or the URL.
fn target_columns(to: &RedirectTarget) -> (Option<LeafId>, Option<&str>) {
    match to {
        RedirectTarget::Leaf(leaf) => (Some(*leaf), None),
        RedirectTarget::Url(url) => (None, Some(url.as_str())),
    }
}

/// The redirect with this identifier.
pub(crate) async fn find(exec: &Exec<'_>, id: RedirectId) -> Result<Option<Redirect>, Error> {
    let row: Option<RedirectRow> = exec
        .table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)?;
    row.map(RedirectRow::redirect).transpose()
}

/// The redirect of a site from a normalized path.
pub(crate) async fn find_from(
    exec: &Exec<'_>,
    site: &str,
    from: &str,
) -> Result<Option<Redirect>, Error> {
    let row: Option<RedirectRow> = exec
        .table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("site").eq(site) & col("from_path").eq(from))
        .first()
        .await
        .map_err(query_error)?;
    row.map(RedirectRow::redirect).transpose()
}

/// The identifiers of the redirects of a site from a normalized path: none or one.
pub(crate) async fn ids_from(
    exec: &Exec<'_>,
    site: &str,
    from: &str,
) -> Result<Vec<RedirectId>, Error> {
    exec.table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("site").eq(site) & col("from_path").eq(from))
        .pluck("id")
        .await
        .map_err(query_error)
}

/// Every redirect of a site, newest first, then by `from` ascending (by code point).
pub(crate) async fn of_site(exec: &Exec<'_>, site: &str) -> Result<Vec<Redirect>, Error> {
    let rows: Vec<RedirectRow> = exec
        .table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("site").eq(site))
        .order_by(col("created_at").desc())
        .order_by("from_path")
        .get()
        .await
        .map_err(query_error)?;
    redirects(rows)
}

/// Inserts a redirect.
pub(crate) async fn insert(exec: &Exec<'_>, redirect: &Redirect) -> Result<(), Error> {
    let (leaf, url) = target_columns(&redirect.to);
    exec.table(REDIRECTS)
        .map_err(Error::from)?
        .insert(values! {
            id: redirect.id,
            site: redirect.site.as_str(),
            from_path: redirect.from.as_str(),
            target_leaf_id: leaf,
            target_url: url,
            status_code: i64::from(redirect.status.code()),
            origin: redirect.origin.as_str(),
            created_at: crate::clock::truncate_to_millis(redirect.created_at),
            updated_at: crate::clock::truncate_to_millis(redirect.updated_at),
        })
        .await
        .map_err(query_error)?;
    Ok(())
}

/// Writes the `from`, target, type, origin and `updated_at` of a stored redirect; its site and
/// `created_at` stay.
pub(crate) async fn update(exec: &Exec<'_>, redirect: &Redirect) -> Result<(), Error> {
    let (leaf, url) = target_columns(&redirect.to);
    exec.table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("id").eq(redirect.id))
        .update(values! {
            from_path: redirect.from.as_str(),
            target_leaf_id: leaf,
            target_url: url,
            status_code: i64::from(redirect.status.code()),
            origin: redirect.origin.as_str(),
            updated_at: crate::clock::truncate_to_millis(redirect.updated_at),
        })
        .await
        .map_err(query_error)?;
    Ok(())
}

/// Deletes the redirect with this identifier.
pub(crate) async fn delete(exec: &Exec<'_>, id: RedirectId) -> Result<(), Error> {
    exec.table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("id").eq(id))
        .delete()
        .await
        .map_err(query_error)?;
    Ok(())
}

/// The identifiers among `ids` that a redirect still has.
pub(crate) async fn existing_in(exec: &Exec<'_>, ids: &[Uuid]) -> Result<HashSet<Uuid>, Error> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let rows: Vec<Uuid> = exec
        .table(REDIRECTS)
        .map_err(Error::from)?
        .filter(col("id").is_in(ids.to_vec()))
        .pluck("id")
        .await
        .map_err(query_error)?;
    Ok(rows.into_iter().collect())
}

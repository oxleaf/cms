//! How a site answers a path through its redirects, and what that needs to know of the leaves.

use std::collections::HashSet;

use super::{REDIRECT_MAX_HOPS, RedirectStatus, RedirectTarget, path_part, store};
use crate::action::Error;
use crate::id::LeafId;
use crate::schema::SchemaDescription;
use crate::site::Site;
use crate::storage::{Exec, LocalizationState, StorageRead, Variant};

/// What the redirects of a site say about a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// The site has no redirect from the path.
    Nothing,
    /// A redirect answers, but its leaf cannot be reached, or its chain loops or is too long.
    NotFound,
    /// The location to send the client to, a path with the site's prefix or an absolute URL, with
    /// the status of the answer.
    Location(String, RedirectStatus),
}

/// The answer of the site's redirects for a path `path` (normalized, without the prefix).
///
/// A leaf target answers with the site's prefix and the leaf's current path while the leaf is in
/// the tree and enabled on the site (itself and its ancestors), published or not; otherwise the
/// path is not found. An absolute URL answers as it is. A path target answers with the site's
/// prefix when a leaf answers its path or the site has no redirect from it; otherwise the redirect
/// from it is followed, at most [`REDIRECT_MAX_HOPS`] times, and the answer is temporary when any
/// redirect followed is. A path visited twice, or one hop too many, is not found.
///
/// # Errors
///
/// The storage errors of the reads.
pub(crate) async fn lookup(
    exec: &Exec<'_>,
    storage: &dyn StorageRead,
    schema: &SchemaDescription,
    site: &Site,
    path: &str,
) -> Result<Lookup, Error> {
    let Some(mut redirect) = store::find_from(exec, site.handle(), path).await? else {
        return Ok(Lookup::Nothing);
    };
    let mut status = redirect.status;
    let mut hops = 0;
    let mut visited: HashSet<String> = HashSet::from([path.to_owned()]);
    loop {
        let url = match &redirect.to {
            RedirectTarget::Leaf(leaf) => {
                return Ok(match reachable_path(storage, *leaf, site.handle()).await? {
                    Some(path) => Lookup::Location(site.url_path(&path), status),
                    None => Lookup::NotFound,
                });
            }
            RedirectTarget::Url(url) if !url.starts_with('/') => {
                return Ok(Lookup::Location(url.clone(), status));
            }
            RedirectTarget::Url(url) => url.clone(),
        };
        let next_path = path_part(&url);
        let next = if answers(storage, schema, site.handle(), next_path).await? {
            None
        } else {
            store::find_from(exec, site.handle(), next_path).await?
        };
        let Some(next) = next else {
            return Ok(Lookup::Location(site.url_path(&url), status));
        };
        hops += 1;
        if hops > REDIRECT_MAX_HOPS || !visited.insert(next_path.to_owned()) {
            return Ok(Lookup::NotFound);
        }
        if next.status == RedirectStatus::Temporary {
            status = RedirectStatus::Temporary;
        }
        redirect = next;
    }
}

/// Whether a leaf answers a path on a site: a leaf of a routable content type in the tree, enabled
/// and reachable there, with this path and a live version.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn answers(
    storage: &dyn StorageRead,
    schema: &SchemaDescription,
    site: &str,
    path: &str,
) -> Result<bool, Error> {
    let stored = storage.resolve_path(site, path, Variant::Live).await?;
    Ok(stored.is_some_and(|stored| {
        schema
            .content_type(&stored.summary.content_type)
            .is_some_and(|def| def.routable)
    }))
}

/// The current path of a leaf on a site while the leaf is in the tree and enabled and reachable
/// there; `None` otherwise.
async fn reachable_path(
    storage: &dyn StorageRead,
    leaf: LeafId,
    site: &str,
) -> Result<Option<String>, Error> {
    let Some(summary) = storage.head(leaf, site).await? else {
        return Ok(None);
    };
    let enabled = summary.trashed_in.is_none()
        && summary.state == LocalizationState::Enabled
        && summary.reachable;
    Ok(summary.path.filter(|_| enabled))
}

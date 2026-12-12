//! Switching a leaf on and off per site, and the sites of a subtree.
//!
//! Enabling a leaf on a site where it has no localization creates one: a new working draft, empty
//! or as a copy of another site's, with its own slug. Enabling it where it was switched off brings
//! the kept document back as it was, together with the descendants that the leaf's own disable
//! switched off. Disabling switches the leaf off with every enabled descendant; documents, live
//! versions, revisions, schedules, slugs, paths and versions stay as they are on every site.
//!
//! Storage keeps only each leaf's own switch per site and derives whether it is reachable, so the
//! cascade of a disable and its undo follow from one switch; the descendants a call switched are
//! read from the states before and after it.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::shared::with_shared_values;
use super::tree::{depth_first, descendants_on, first_slug, unknown_content_type};
use crate::action::Error;
use crate::id::LeafId;
use crate::storage::{
    Document, LeafSummary, LocalizationState, NewLocalization, ParentRef, Stamp, StorageError,
    StorageRead as _, Tx, Variant, Version,
};

/// What the new working draft of a first localization starts from. Its wire form is lowercase.
///
/// - `Copy`: the `fields` of another site's working draft, unchanged; blocks and list items keep
///   their `_uid`s.
/// - `Empty`: the content type's default document, with the shared values of the group.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum StartFrom {
    /// `copy`, the default: another site's working draft, unchanged.
    #[default]
    Copy,
    /// `empty`: the content type's default document, with the shared values of the group.
    Empty,
}

/// Sites, in group order, where the leaf or a descendant in the tree is enabled: the site set of
/// the `move` rule. Empty for a leaf that is unknown or in the trash.
///
/// # Errors
///
/// The storage errors of the reads (`Unavailable`, `Internal`).
pub async fn enabled_sites_of_subtree(tx: &mut Tx, leaf: LeafId) -> Result<Vec<String>, Error> {
    sites_of_subtree(tx, leaf, enabled).await
}

/// Sites, in group order, where the leaf or a descendant in the tree has a localization, enabled
/// or disabled: the site set of the `delete` rule. Empty for a leaf that is unknown or in the
/// trash.
///
/// # Errors
///
/// The storage errors of the reads (`Unavailable`, `Internal`).
pub async fn document_sites_of_subtree(tx: &mut Tx, leaf: LeafId) -> Result<Vec<String>, Error> {
    sites_of_subtree(tx, leaf, |row| row.state != LocalizationState::Absent).await
}

/// The sites of the leaf's group, in group order, where the leaf or a descendant in the tree has
/// a row that `counts`.
async fn sites_of_subtree(
    tx: &mut Tx,
    leaf: LeafId,
    counts: fn(&LeafSummary) -> bool,
) -> Result<Vec<String>, Error> {
    let rows = tx.localizations(leaf).await?;
    let mut sites = Vec::new();
    for row in rows.iter().filter(|row| row.trashed_in.is_none()) {
        if counts(row)
            || tx
                .find(&descendants_on(&row.site, leaf))
                .await?
                .summaries
                .iter()
                .any(counts)
        {
            sites.push(row.site.clone());
        }
    }
    Ok(sites)
}

/// The derived state `enabled`: the own switch is on and no ancestor's is off on the site.
pub(crate) fn enabled(row: &LeafSummary) -> bool {
    row.state == LocalizationState::Enabled && row.reachable
}

/// The start options of an `EnableLeaf`, which apply only to a leaf without a localization on the
/// site.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StartOptions<'a> {
    pub(crate) start_from: Option<StartFrom>,
    pub(crate) source: Option<&'a str>,
    pub(crate) slug: Option<&'a str>,
}

impl StartOptions<'_> {
    /// Whether the input names a start option.
    fn any(&self) -> bool {
        self.start_from.is_some() || self.source.is_some() || self.slug.is_some()
    }
}

/// A checked `EnableLeaf`: what its write does.
#[derive(Clone, Debug)]
pub(crate) enum Enabling {
    /// The leaf has a localization on the site that is switched off: it comes back as it is.
    Again,
    /// The leaf has no localization on the site: one is created.
    First {
        start_from: StartFrom,
        /// The reference site: the source of a copy, and of the shared values of an empty start.
        reference: String,
        /// The new working draft, with its slug.
        document: Document,
        /// The new localization's path.
        path: String,
    },
}

/// What an `EnableLeaf` wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Enabled {
    /// A localization was created.
    pub(crate) created_document: bool,
    /// For a created localization: what it started from, and the source site of a copy.
    pub(crate) start_from: Option<StartFrom>,
    pub(crate) source: Option<String>,
    /// The localization's current slug and path, and its working draft's version.
    pub(crate) slug: String,
    pub(crate) path: String,
    pub(crate) version: Version,
    /// The descendants the call switched on again, depth-first in sibling order.
    pub(crate) cascaded: Vec<LeafId>,
}

/// The reference site of a first enable on a site: `source` when given; else the site that site
/// follows (`follows`), when the leaf has a localization there; else the first site of the group,
/// in group order, where the leaf has a localization. `None` when the leaf has none.
pub(crate) fn reference_site<'a>(
    rows: &'a [LeafSummary],
    follows: Option<&'a str>,
    source: Option<&'a str>,
) -> Option<&'a str> {
    if let Some(source) = source {
        return Some(source);
    }
    let localized = |row: &&LeafSummary| row.state != LocalizationState::Absent;
    follows
        .and_then(|followed| {
            rows.iter()
                .filter(localized)
                .find(|row| row.site == followed)
        })
        .or_else(|| rows.iter().find(localized))
        .map(|row| row.site.as_str())
}

/// The checks of an `EnableLeaf` of `leaf` on `site`, in order, against the state the `Tx` sees;
/// they write nothing:
///
/// 1. the leaf has a row on `site` (`NotFound`) and is not in the trash (`Trashed`);
/// 2. it is not enabled there (`Conflict`, `already_enabled`);
/// 3. its parent leaf is enabled there (`Conflict`, `parent_not_enabled`, details `{ sites }`);
/// 4. switched off: no start option (`Conflict`, `document_exists`);
/// 5. without a localization: the reference site belongs to the leaf's group (`NotAllowedHere`,
///    `other_site_group`); a copy needs a localization there (`Conflict`, `no_source_document`);
///    the slug (`ValidationFailed`, a problem on `@slug`).
///
/// # Errors
///
/// The errors of the checks; the storage errors of the reads.
pub(crate) async fn plan_enable(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    options: StartOptions<'_>,
) -> Result<Enabling, Error> {
    let rows = tx.localizations(leaf).await?;
    let row = match row_on(&rows, leaf, site) {
        Ok(row) => row,
        Err(error) => return Err(crate::editorial::trash::completed(tx, leaf, error).await),
    };
    if enabled(row) {
        return Err(Error::conflict(
            "already_enabled",
            json!({ "site": site }),
            format!("The leaf is already enabled on {site}."),
        ));
    }
    if let ParentRef::Leaf(parent) = row.parent {
        let parent_enabled = tx.head(parent, site).await?.as_ref().is_some_and(enabled);
        if !parent_enabled {
            return Err(Error::conflict(
                "parent_not_enabled",
                json!({ "sites": [site] }),
                format!("The parent {parent} is not enabled on {site}."),
            ));
        }
    }
    if row.state != LocalizationState::Absent {
        if options.any() {
            return Err(Error::conflict(
                "document_exists",
                json!({ "site": site }),
                format!(
                    "The leaf has a document on {site}, which comes back as it is: enable it \
                     without start_from, source or slug."
                ),
            ));
        }
        return Ok(Enabling::Again);
    }

    let start_from = options.start_from.unwrap_or_default();
    let shared = tx.shared();
    let group = row.site_group.as_str();
    if let Some(source) = options.source
        && !shared
            .sites
            .site(source)
            .is_some_and(|source| source.site_group() == group)
    {
        return Err(Error::not_allowed_here(
            "other_site_group",
            json!({}),
            format!("The site {source} belongs to another site group than {site}."),
        ));
    }
    let registry = std::sync::Arc::clone(&tx.shared().sites);
    let follows = registry.site(site).and_then(super::Site::follows);
    let reference = reference_site(&rows, follows, options.source).and_then(|reference| {
        rows.iter()
            .find(|row| row.site == reference && row.state != LocalizationState::Absent)
    });
    let Some(reference) = reference else {
        if start_from == StartFrom::Copy {
            let source = options.source.unwrap_or(site);
            return Err(Error::conflict(
                "no_source_document",
                json!({ "source": source }),
                format!("The leaf has no document on {source} to copy."),
            ));
        }
        // Every leaf in the tree has a localization somewhere; without one there is nothing to
        // take shared values from.
        return Err(Error::conflict(
            "no_source_document",
            json!({ "source": null }),
            format!("The leaf has no document on any site of {group}."),
        ));
    };
    let Some(stored) = tx.load(leaf, &reference.site, Variant::Draft).await? else {
        return Err(Error::conflict(
            "no_source_document",
            json!({ "source": reference.site }),
            format!("The leaf has no document on {} to copy.", reference.site),
        ));
    };
    let fields = match start_from {
        StartFrom::Copy => stored.document.fields,
        StartFrom::Empty => {
            let blank = shared
                .schema
                .blank(&row.content_type)
                .map_err(|_| unknown_content_type(&row.content_type))?;
            with_shared_values(
                &shared.schema,
                &row.content_type,
                blank,
                &stored.document.fields,
            )?
        }
    };
    let base = reference.slug.clone().unwrap_or_default();
    let (slug, path) = first_slug(tx, row, options.slug, &base).await?;
    Ok(Enabling::First {
        start_from,
        reference: reference.site.clone(),
        document: Document { slug, fields },
        path,
    })
}

/// Writes a checked `EnableLeaf` with `stamp`: switches a kept localization on again, or creates
/// the first one with its working draft at version 1 and no live version. Records no revision:
/// the caller records the first one of a created localization.
///
/// # Errors
///
/// `ValidationFailed` (`validation.slug.taken`) when a sibling took the slug after the checks;
/// the storage errors of the reads and writes.
pub(crate) async fn write_enable(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    enabling: Enabling,
    stamp: Stamp,
) -> Result<Enabled, Error> {
    match enabling {
        Enabling::Again => {
            let before = states_below(tx, leaf, site).await?;
            tx.set_enabled(leaf, site, true, stamp).await?;
            let cascaded = switched(tx, leaf, site, &before, true).await?;
            let head = head_of(tx, leaf, site).await?;
            Ok(Enabled {
                created_document: false,
                start_from: None,
                source: None,
                slug: head.slug.unwrap_or_default(),
                path: head.path.unwrap_or_default(),
                version: head.version.unwrap_or(Version::FIRST),
                cascaded,
            })
        }
        Enabling::First {
            start_from,
            reference,
            document,
            path,
        } => {
            let slug = document.slug.clone();
            let version = tx
                .create_localization(leaf, site, NewLocalization { document, stamp })
                .await
                .map_err(|error| match error {
                    StorageError::PathTaken { .. } => super::tree::slug_taken(),
                    error => Error::from(error),
                })?;
            Ok(Enabled {
                created_document: true,
                start_from: Some(start_from),
                source: (start_from == StartFrom::Copy).then_some(reference),
                slug,
                path,
                version,
                cascaded: Vec::new(),
            })
        }
    }
}

/// The checks of a `DisableLeaf` of `leaf` on `site`, in order: the leaf has a row on `site`
/// (`NotFound`), is not in the trash (`Trashed`) and is enabled there (`Conflict`, `not_enabled`,
/// details `{ site }`). They write nothing.
///
/// # Errors
///
/// The errors of the checks; the storage errors of the reads.
pub(crate) async fn check_disable(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<(), Error> {
    let rows = tx.localizations(leaf).await?;
    let row = match row_on(&rows, leaf, site) {
        Ok(row) => row,
        Err(error) => return Err(crate::editorial::trash::completed(tx, leaf, error).await),
    };
    if !enabled(row) {
        return Err(Error::conflict(
            "not_enabled",
            json!({ "site": site }),
            format!("The leaf is not enabled on {site}."),
        ));
    }
    Ok(())
}

/// Writes a checked `DisableLeaf` with `stamp`: the leaf's own switch on `site` goes off, and so,
/// through it, every enabled descendant there. Returns those descendants, depth-first in sibling
/// order.
///
/// # Errors
///
/// The storage errors of the reads and the write.
pub(crate) async fn write_disable(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    stamp: Stamp,
) -> Result<Vec<LeafId>, Error> {
    let before = states_below(tx, leaf, site).await?;
    tx.set_enabled(leaf, site, false, stamp).await?;
    switched(tx, leaf, site, &before, false).await
}

/// The leaf's row on `site` among its rows, for a leaf in the tree.
///
/// # Errors
///
/// `NotFound` for a leaf without a row there (unknown, or not in the site's group); `Trashed` for
/// a leaf in the trash.
fn row_on<'a>(rows: &'a [LeafSummary], leaf: LeafId, site: &str) -> Result<&'a LeafSummary, Error> {
    let Some(row) = rows.iter().find(|row| row.site == site) else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    if let Some(item) = row.trashed_in {
        return Err(Error::from(StorageError::Trashed { leaf, item }));
    }
    Ok(row)
}

/// Whether each descendant of `leaf` with a localization on `site` is enabled there.
async fn states_below(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
) -> Result<HashMap<LeafId, bool>, Error> {
    Ok(tx
        .find(&descendants_on(site, leaf))
        .await?
        .summaries
        .iter()
        .map(|row| (row.id, enabled(row)))
        .collect())
}

/// The descendants of `leaf` on `site` that are now `on` (enabled, or not) and were not before,
/// depth-first in sibling order.
async fn switched(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    before: &HashMap<LeafId, bool>,
    on: bool,
) -> Result<Vec<LeafId>, Error> {
    let below = tx.find(&descendants_on(site, leaf)).await?.summaries;
    let rank = depth_first(
        leaf,
        below.iter().map(|row| (row.id, row.parent, row.position)),
    );
    let mut changed: Vec<(usize, LeafId)> = below
        .iter()
        .filter(|row| enabled(row) == on && before.get(&row.id).copied() == Some(!on))
        .map(|row| (rank.get(&row.id).copied().unwrap_or(usize::MAX), row.id))
        .collect();
    changed.sort_unstable_by_key(|(rank, _)| *rank);
    Ok(changed.into_iter().map(|(_, id)| id).collect())
}

/// The leaf's row on `site` as the `Tx` sees it now.
async fn head_of(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<LeafSummary, Error> {
    tx.head(leaf, site)
        .await?
        .ok_or_else(|| Error::not_found("leaf", leaf.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_forms_of_the_start_are_lowercase_and_copy_is_the_default() {
        assert_eq!(
            serde_json::to_value(StartFrom::Copy).expect("serializes"),
            "copy"
        );
        assert_eq!(
            serde_json::to_value(StartFrom::Empty).expect("serializes"),
            "empty"
        );
        assert_eq!(StartFrom::default(), StartFrom::Copy);
    }
}

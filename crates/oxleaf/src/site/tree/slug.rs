//! What a slug may not be, and the slug of a new leaf.
//!
//! A slug for a leaf on a site is checked in this order; the first failing check gives the problem
//! and the checks after it are skipped:
//!
//! | # | Check | Message key |
//! |---|---|---|
//! | 1 | The home leaf's slug is the empty string | `validation.slug.home` |
//! | 2 | Any other leaf's slug is not empty | `validation.slug.required` |
//! | 3 | After normalization it matches `^[a-z0-9]+(-[a-z0-9]+)*$` | `validation.slug.invalid` |
//! | 4 | It has at most 100 characters | `validation.maxLength` (`max` 100) |
//! | 5 | No resulting URL path of the leaf or a descendant on the site is blocked | `validation.slug.reserved` |
//! | 6 | No resulting path of the leaf or a descendant on the site has more than 1024 characters | `validation.slug.pathTooLong` (`max` 1024) |
//! | 7 | No sibling uses it on the site | `validation.slug.taken` |
//!
//! Every problem has the field path `@slug` and the tier `save`.
//!
//! A slug saved on a localization with a live version waits in the working draft; [`apply_slug`]
//! makes it the current slug when its moment comes, and checks 5 to 7 again then.

use std::collections::HashSet;

use laravel::time::Timestamp;

use super::{MAX_PATH_CHARS, MAX_SLUG_CHARS, is_valid_slug, normalize, path_of, slugify};
use crate::action::Error;
use crate::id::LeafId;
use crate::query::{Load, OrderBy, OrderKey, QuerySpec, ReadScope, SystemKey, TreeSet};
use crate::schema::{FieldPath, Problem, Tier};
use crate::site::{Site, SiteRegistry};
use crate::storage::{
    ParentRef, PathChange, Stamp, StampActor, StampNames, StampSource, StorageError,
    StorageRead as _, Tx, Variant,
};

/// The field path of a problem with a slug: `@slug`, which no field handle can equal.
const SLUG_PATH: &str = "@slug";

/// The first segments of a URL path that are reserved on every host.
const RESERVED: [&str; 6] = ["__oxleaf", "_data", "up", "storage", "vendor", "build"];

/// The first segments of a URL path that are reserved on the admin's host as well.
const ADMIN_RESERVED: [&str; 2] = ["admin", "mcp"];

/// Checks a slug for an existing leaf on a site against the state the `Tx` sees (checks 1 to 7)
/// and returns it normalized (steps 1 to 5 of [`slugify`](super::slugify), without the cut).
/// Uniqueness is against the current slugs of the siblings with a localization on the site, the
/// leaf itself left out; the resulting paths of the leaf's descendants on the site are checked too.
///
/// # Errors
///
/// - `ValidationFailed` with one problem on `@slug` for the first failing check.
/// - `NotFound` for an unknown site, and for a leaf that is unknown, in the trash or not in the
///   site's group.
/// - The storage errors of the reads.
pub async fn check_slug(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    slug: &str,
) -> Result<String, Error> {
    let shared = tx.shared();
    let Some(on_site) = shared.sites.site(site) else {
        return Err(Error::not_found("site", site));
    };
    let around = Around::read(tx, leaf, site).await?;
    if around.home {
        return home(Some(slug)).map_err(|problem| Error::validation_failed(vec![problem]));
    }
    around
        .place(&shared.sites, on_site)
        .given(slug)
        .map_err(|problem| Error::validation_failed(vec![problem]))
}

/// Makes a draft slug the current slug of a leaf on a site, in the transaction of the action
/// whose moment it is:
///
/// 1. When `slug` equals the current slug, nothing happens and the result is empty.
/// 2. Checks 5, 6 and 7 run again against the state the `Tx` sees; a failing check fails with
///    `ValidationFailed` and the problem on `@slug`, and no path changes.
/// 3. The current slug becomes `slug`, and the paths of the leaf and of every descendant with a
///    localization on the site are recomputed. Other sites are untouched.
/// 4. The result lists every changed path, in ascending order of the old path.
///
/// `slug` is a draft slug, normalized when it was saved.
///
/// # Errors
///
/// - `ValidationFailed` with one problem on `@slug`, also when a sibling took the slug or a path
///   grew too long after the checks.
/// - `NotFound` for an unknown site, and for a leaf that is unknown, in the trash or not in the
///   site's group.
/// - The storage errors of the reads and the write.
pub async fn apply_slug(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    slug: &str,
) -> Result<Vec<PathChange>, Error> {
    let at = tx.shared().clock.now();
    apply_at(tx, leaf, site, slug, at).await
}

/// [`apply_slug`] at the time of the action that applies it: the structural write is stamped
/// with `at`.
///
/// # Errors
///
/// As [`apply_slug`].
pub(crate) async fn apply_at(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    slug: &str,
    at: Timestamp,
) -> Result<Vec<PathChange>, Error> {
    let shared = tx.shared();
    let Some(on_site) = shared.sites.site(site) else {
        return Err(Error::not_found("site", site));
    };
    let around = Around::read(tx, leaf, site).await?;
    if around.current.as_deref() == Some(slug) {
        return Ok(Vec::new());
    }
    if around.home {
        return Err(Error::validation_failed(vec![problem(
            "validation.slug.home",
        )]));
    }
    if let Some(problem) = around.place(&shared.sites, on_site).placed(slug) {
        return Err(Error::validation_failed(vec![problem]));
    }
    // Only the time of a structural write is stored.
    let stamp = Stamp {
        actor: StampActor::System,
        source: StampSource::Admin,
        at,
        names: StampNames::default(),
    };
    tx.set_slug(leaf, site, slug, stamp)
        .await
        .map_err(|error| match error {
            StorageError::PathTaken { .. } => taken(),
            StorageError::PathTooLong { .. } => Error::validation_failed(vec![path_too_long()]),
            error => Error::from(error),
        })
}

/// What a slug of an existing leaf on a site is checked against, as the `Tx` sees it.
struct Around {
    /// The leaf is the home leaf, whose slug is always the empty string.
    home: bool,
    /// The leaf's current slug on the site; `None` without a localization there.
    current: Option<String>,
    routable: bool,
    parent: ParentRef,
    /// The parent leaf's current path on the site; empty under a root.
    parent_path: String,
    /// The current slugs of the leaf's siblings with a localization on the site.
    taken: HashSet<String>,
    /// The paths of the leaf's descendants with a localization on the site, after the leaf's own
    /// path.
    below: Vec<String>,
}

impl Around {
    /// Reads the leaf's place on the site: its parent's path, its siblings' slugs and its
    /// descendants' paths.
    ///
    /// # Errors
    ///
    /// `NotFound` for a leaf that is unknown, in the trash or not in the site's group; the storage
    /// errors of the reads.
    async fn read(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<Around, Error> {
        let shared = tx.shared();
        let summary = match tx.head(leaf, site).await? {
            Some(summary) if summary.trashed_in.is_none() => summary,
            _ => return Err(Error::not_found("leaf", leaf.to_string())),
        };
        if summary.parent == ParentRef::SiteRoot {
            return Ok(Around {
                home: true,
                current: summary.slug,
                routable: true,
                parent: summary.parent,
                parent_path: String::new(),
                taken: HashSet::new(),
                below: Vec::new(),
            });
        }

        let parent_path = match summary.parent {
            ParentRef::Leaf(parent) => tx
                .head(parent, site)
                .await?
                .and_then(|parent| parent.path)
                .unwrap_or_default(),
            ParentRef::SiteRoot | ParentRef::DataRoot => String::new(),
        };
        let taken = tx
            .find(&children(site, summary.parent, false))
            .await?
            .summaries
            .into_iter()
            .filter(|sibling| sibling.id != leaf)
            .filter_map(|sibling| sibling.slug)
            .collect();
        let below = match &summary.path {
            Some(current) => tx
                .find(&descendants(site, leaf))
                .await?
                .summaries
                .into_iter()
                .filter_map(|descendant| descendant.path)
                .filter_map(|path| path.strip_prefix(current.as_str()).map(str::to_owned))
                .collect(),
            None => Vec::new(),
        };
        let routable = match shared.schema.content_type(&summary.content_type) {
            Some(def) => def.routable,
            None => summary.parent != ParentRef::DataRoot && !parent_path.starts_with("/_data/"),
        };
        Ok(Around {
            home: false,
            current: summary.slug,
            routable,
            parent: summary.parent,
            parent_path,
            taken,
            below,
        })
    }

    /// The place of a slug that is not the home leaf's, on `site`.
    fn place<'a>(&'a self, sites: &'a SiteRegistry, site: &'a Site) -> SlugPlace<'a> {
        SlugPlace {
            sites,
            site,
            routable: self.routable,
            parent: self.parent,
            parent_path: &self.parent_path,
            taken: self.taken.clone(),
            below: self.below.clone(),
        }
    }
}

/// The answer to two siblings that would share a current slug: the database's unique path is the
/// backstop of the check under concurrent writes, and a write that hits it gets the problem that
/// check 7 gives.
pub(crate) fn taken() -> Error {
    Error::validation_failed(vec![problem("validation.slug.taken")])
}

/// The slug of the home leaf: always the empty string. A given slug other than `""` fails check 1.
pub(super) fn home(slug: Option<&str>) -> Result<String, Problem> {
    match slug {
        None | Some("") => Ok(String::new()),
        Some(_) => Err(problem("validation.slug.home")),
    }
}

/// Where a slug goes on one site, for a leaf that is not the home leaf: what checks 5 to 7
/// compare it with.
pub(super) struct SlugPlace<'a> {
    pub(super) sites: &'a SiteRegistry,
    pub(super) site: &'a Site,
    /// The leaf's content type is routable: only a routable leaf has a URL path.
    pub(super) routable: bool,
    pub(super) parent: ParentRef,
    /// The parent leaf's current path on the site; not read under a root.
    pub(super) parent_path: &'a str,
    /// The current slugs of the leaf's siblings with a localization on the site.
    pub(super) taken: HashSet<String>,
    /// The paths of the leaf's descendants with a localization on the site, after the leaf's own
    /// path (`/team`).
    pub(super) below: Vec<String>,
}

impl SlugPlace<'_> {
    /// A slug a client gave: checks 2 to 7, then the normalized slug.
    pub(super) fn given(&self, slug: &str) -> Result<String, Problem> {
        if slug.is_empty() {
            return Err(problem("validation.slug.required"));
        }
        let slug = normalize(slug);
        if !is_valid_slug(&slug) {
            return Err(problem("validation.slug.invalid"));
        }
        if slug.chars().count() > MAX_SLUG_CHARS {
            return Err(problem("validation.maxLength").with("max", MAX_SLUG_CHARS));
        }
        match self.placed(&slug) {
            Some(problem) => Err(problem),
            None => Ok(slug),
        }
    }

    /// The slug Oxleaf derives for a new leaf without a given one: `base` is the slug of the
    /// title, or the content type's handle when that is empty. The slug is `base` when it passes
    /// checks 5 and 7, else the first of `base-2`, `base-3`, … that does, with `base` cut so that
    /// the result has at most 100 characters. Check 6 then applies to the result.
    pub(super) fn derived(&self, title: &str, content_type: &str) -> Result<String, Problem> {
        self.derived_from(&slugify(title), content_type)
    }

    /// The slug Oxleaf derives from `base`, a slug: `base`, or the content type's handle when
    /// `base` is empty, when it passes checks 5 and 7, else the first of `base-2`, `base-3`, …
    /// that does. Check 6 then applies to the result.
    pub(super) fn derived_from(&self, base: &str, content_type: &str) -> Result<String, Problem> {
        let mut base = base.to_owned();
        if base.is_empty() {
            base = content_type.to_owned();
        }
        // Each sibling's slug and each site prefix blocks at most one candidate.
        let tries = self.taken.len() + self.sites.sites().count() + 2;
        let slug = std::iter::once(base.clone())
            .chain((2..).map(|n| numbered(&base, n)))
            .take(tries)
            .find(|candidate| !self.is_reserved_or_taken(candidate))
            .ok_or_else(|| problem("validation.slug.taken"))?;
        let path = path_of(self.parent, self.parent_path, &slug);
        if self.is_too_long(&path) {
            return Err(path_too_long());
        }
        Ok(slug)
    }

    /// Checks 5 to 7 of a valid slug: the first problem, or `None`.
    fn placed(&self, slug: &str) -> Option<Problem> {
        let path = path_of(self.parent, self.parent_path, slug);
        if self.is_reserved(&path) {
            Some(problem("validation.slug.reserved"))
        } else if self.is_too_long(&path) {
            Some(path_too_long())
        } else if self.taken.contains(slug) {
            Some(problem("validation.slug.taken"))
        } else {
            None
        }
    }

    /// Whether a slug fails check 5 or check 7.
    fn is_reserved_or_taken(&self, slug: &str) -> bool {
        self.taken.contains(slug) || self.is_reserved(&path_of(self.parent, self.parent_path, slug))
    }

    /// Check 5: the URL path of the leaf at `path`, or of a descendant, is blocked.
    fn is_reserved(&self, path: &str) -> bool {
        self.routable
            && self
                .paths(path)
                .any(|path| self.is_blocked(&self.site.url_path(&path)))
    }

    /// Check 6: the leaf at `path`, or a descendant, has a path of more than 1024 characters.
    fn is_too_long(&self, path: &str) -> bool {
        self.paths(path)
            .any(|path| path.chars().count() > MAX_PATH_CHARS)
    }

    /// The path of the leaf at `path` and the paths of its descendants.
    fn paths<'p>(&'p self, path: &'p str) -> impl Iterator<Item = String> + 'p {
        std::iter::once(path.to_owned())
            .chain(self.below.iter().map(move |rest| format!("{path}{rest}")))
    }

    /// Whether a URL path on the site is blocked.
    fn is_blocked(&self, url_path: &str) -> bool {
        blocked(self.sites, self.site, url_path)
    }
}

/// Whether a URL path on `site` is blocked: its first segment is reserved on the site's host, or
/// another site on the same host with a longer prefix would capture it.
pub(super) fn blocked(sites: &SiteRegistry, site: &Site, url_path: &str) -> bool {
    let first = url_path
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    if RESERVED.contains(&first) {
        return true;
    }
    let host = site.host_key();
    if host == sites.admin_host_key() && ADMIN_RESERVED.contains(&first) {
        return true;
    }
    sites
        .sites()
        .filter(|other| other.host_key() == host && other.prefix().len() > site.prefix().len())
        .any(|other| {
            let prefix = other.prefix();
            url_path == prefix
                || url_path
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// `base-n`, with `base` cut so that the result has at most 100 characters.
fn numbered(base: &str, n: u32) -> String {
    let suffix = format!("-{n}");
    let room = MAX_SLUG_CHARS.saturating_sub(suffix.len());
    let cut: String = base.chars().take(room).collect();
    format!("{}{suffix}", cut.trim_end_matches('-'))
}

/// A problem with the slug, without arguments.
fn problem(key: &str) -> Problem {
    Problem::new(FieldPath::from(SLUG_PATH), key, Tier::Save)
}

/// Check 6's problem.
fn path_too_long() -> Problem {
    problem("validation.slug.pathTooLong").with("max", MAX_PATH_CHARS)
}

/// The working-draft summaries of the children of `parent` on `site`, in sibling order:
/// placeholders included with `include_absent`, else only the children with a localization there.
pub(super) fn children(site: &str, parent: ParentRef, include_absent: bool) -> QuerySpec {
    summaries(site, TreeSet::ChildrenOf(parent), include_absent)
}

/// The working-draft summaries of the descendants of `leaf` with a localization on `site`.
pub(crate) fn descendants(site: &str, leaf: LeafId) -> QuerySpec {
    summaries(site, TreeSet::DescendantsOf(leaf), false)
}

fn summaries(site: &str, tree: TreeSet, include_absent: bool) -> QuerySpec {
    QuerySpec {
        site: Some(site.to_owned()),
        variant: Variant::Draft,
        include_absent,
        content_types: None,
        ids: None,
        tree: Some(tree),
        scope: ReadScope::all(),
        filters: Vec::new(),
        statuses: None,
        matching: None,
        order: vec![OrderKey {
            by: OrderBy::System(SystemKey::Position),
            descending: false,
        }],
        limit: None,
        offset: 0,
        load: Load::Summaries,
        child_count: false,
        values: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_slug_keeps_to_100_characters() {
        assert_eq!(numbered("hello-oxleaf", 2), "hello-oxleaf-2");
        let long = numbered(&"a".repeat(100), 12);
        assert_eq!(long.len(), 100);
        assert!(long.ends_with("a-12"));
        let base = format!("{}-b", "a".repeat(97));
        assert_eq!(numbered(&base, 2), format!("{}-2", "a".repeat(97)));
    }

    #[test]
    fn the_home_leaf_takes_only_the_empty_slug() {
        assert_eq!(home(None), Ok(String::new()));
        assert_eq!(home(Some("")), Ok(String::new()));
        let problem = home(Some("home")).expect_err("a slug for the home leaf");
        assert_eq!(problem.key, "validation.slug.home");
        assert_eq!(problem.path.as_str(), SLUG_PATH);
        assert_eq!(problem.tier, Tier::Save);
    }
}

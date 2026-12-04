//! The tree and localizations (docs/spec/storage.md 6): creating a leaf and a localization
//! (6.2), the path rule (6.3), `reachable` and the stored status (6.4, 6.5), the display title of
//! placeholders (4.5), sibling positions, and the tree's row in `oxleaf_trees` that serializes
//! the structural writes of one tree (5.5 rule 6). Slugs, the enabled switch, moves and reorders
//! are in `moves.rs`, the trash in `trash.rs`; both build on what is here.
//!
//! A primitive checks what the stored data needs to stay consistent, in the order the spec
//! gives, before it writes anything: a primitive that fails with any error other than `Busy` or
//! `Database` has written nothing (5.5 rule 9).

use std::collections::HashMap;

use super::derived::{self, Derived, Previous};
use super::exec::{Bind, Exec, Shared};
use super::index_state;
use super::limits::{MAX_DEPTH, MAX_PATH_BYTES, MAX_SLUG_BYTES};
use super::rows::{self, LocRow, StampColumns, read_rows, status_case};
use super::{LocalizationState, NewLeaf, NewLocalization, ParentRef, StorageError, Version};
use crate::id::LeafId;

// --- The tree's row (5.5 rule 6) -----------------------------------------------------------------

/// Takes the row lock of the tree of `group` before a structural write reads what it checks, so
/// that concurrent structural writes in one tree run one after the other. On Postgres the row is
/// locked with `FOR UPDATE` (and created at version 0 when the group has none yet); on SQLite the
/// transaction already holds the database's write lock (5.5 rule 8). The version itself grows in
/// [`bump_tree`], once the write is done, so a write that fails a check changes nothing.
pub(crate) async fn lock_tree(exec: &mut Exec<'_>, group: &str) -> Result<(), StorageError> {
    let lock = exec.backend().for_update_of("oxleaf_trees");
    if lock.is_empty() {
        return Ok(());
    }
    let select = format!("SELECT tree_version FROM oxleaf_trees WHERE site_group = $1{lock}");
    if exec
        .fetch_optional(&select, vec![group.into()])
        .await?
        .is_none()
    {
        exec.execute(
            "INSERT INTO oxleaf_trees (site_group, tree_version) VALUES ($1, 0) \
             ON CONFLICT (site_group) DO NOTHING",
            vec![group.into()],
        )
        .await?;
        exec.fetch_optional(&select, vec![group.into()]).await?;
    }
    Ok(())
}

/// Locks the tree of an existing leaf (as [`lock_tree`]) and returns the leaf's group; `None`
/// for an unknown leaf.
pub(crate) async fn lock_tree_of_leaf(
    exec: &mut Exec<'_>,
    leaf: LeafId,
) -> Result<Option<String>, StorageError> {
    let lock = exec.backend().for_update_of("t");
    if !lock.is_empty() {
        let sql = format!(
            "SELECT t.site_group FROM oxleaf_leaves l \
             JOIN oxleaf_trees t ON t.site_group = l.site_group WHERE l.id = $1{lock}"
        );
        if let Some(row) = exec.fetch_optional(&sql, vec![leaf.into()]).await? {
            return Ok(Some(row.text("site_group")?));
        }
    }
    let Some(row) = exec
        .fetch_optional(
            "SELECT site_group FROM oxleaf_leaves WHERE id = $1",
            vec![leaf.into()],
        )
        .await?
    else {
        return Ok(None);
    };
    let group = row.text("site_group")?;
    lock_tree(exec, &group).await?;
    Ok(Some(group))
}

/// Increments `tree_version` of the tree's row, creating the row if needed: the last statement
/// of every structural write.
pub(crate) async fn bump_tree(exec: &mut Exec<'_>, group: &str) -> Result<(), StorageError> {
    let changed = exec
        .execute(
            "UPDATE oxleaf_trees SET tree_version = tree_version + 1 WHERE site_group = $1",
            vec![group.into()],
        )
        .await?;
    if changed == 0 {
        exec.execute(
            "INSERT INTO oxleaf_trees (site_group, tree_version) VALUES ($1, 1)",
            vec![group.into()],
        )
        .await?;
    }
    Ok(())
}

// --- Slugs and paths (2.6, 6.3) ------------------------------------------------------------------

/// A slug is at most 255 bytes and holds no `/`; it is empty exactly for the root leaf (2.6).
/// Slug normalization and reserved slugs are multisite's rules, not storage's.
pub(crate) fn check_slug(slug: &str, root: bool) -> Result<(), StorageError> {
    let valid = if root {
        slug.is_empty()
    } else {
        !slug.is_empty() && slug.len() <= MAX_SLUG_BYTES && !slug.contains('/')
    };
    if valid {
        Ok(())
    } else {
        Err(StorageError::InvalidSlug {
            slug: slug.to_owned(),
        })
    }
}

/// The path of a localization from its effective slug (6.3): `/` for the root leaf, `/` + slug
/// for a child of the root leaf, `/_data/` + slug for a direct child of `/_data`, and the
/// parent's path on that site + `/` + slug for any other leaf.
pub(crate) fn path_of(parent: ParentRef, parent_path: &str, slug: &str) -> String {
    match parent {
        ParentRef::SiteRoot => "/".to_owned(),
        ParentRef::DataRoot => format!("/_data/{slug}"),
        ParentRef::Leaf(_) if parent_path == "/" => format!("/{slug}"),
        ParentRef::Leaf(_) => format!("{parent_path}/{slug}"),
    }
}

/// `PathTooLong` above 1,024 bytes (2.6).
pub(crate) fn check_path(site: &str, path: &str) -> Result<(), StorageError> {
    if path.len() > MAX_PATH_BYTES {
        return Err(StorageError::PathTooLong {
            site: site.to_owned(),
            bytes: path.len(),
        });
    }
    Ok(())
}

/// `PathTaken` when a leaf outside the trash has the path on the site.
pub(crate) async fn check_path_free(
    exec: &mut Exec<'_>,
    site: &str,
    path: &str,
) -> Result<(), StorageError> {
    let row = exec
        .fetch_optional(
            "SELECT leaf_id FROM oxleaf_localizations WHERE site = $1 AND path = $2 AND NOT trashed",
            vec![site.into(), path.into()],
        )
        .await?;
    match row {
        Some(row) => Err(StorageError::PathTaken {
            site: site.to_owned(),
            path: path.to_owned(),
            by: rows::leaf_id(&row, "leaf_id")?,
        }),
        None => Ok(()),
    }
}

/// The condition on `parent_id` of a leaf's siblings, with `$n` for a parent leaf.
pub(crate) fn parent_clause(parent: Option<LeafId>, n: usize) -> String {
    match parent {
        Some(_) => format!("parent_id = ${n}"),
        None => "parent_id IS NULL".to_owned(),
    }
}

/// The parent leaf of a stored parent, if any.
pub(crate) const fn parent_leaf(parent: ParentRef) -> Option<LeafId> {
    match parent {
        ParentRef::Leaf(parent) => Some(parent),
        ParentRef::SiteRoot | ParentRef::DataRoot => None,
    }
}

// --- A leaf's row and its siblings (3.2, 6.2, 6.6) --------------------------------------------------

/// The row of a leaf in `oxleaf_leaves`: its place in the tree.
#[derive(Clone, Debug)]
pub(crate) struct LeafRow {
    pub(crate) site_group: String,
    pub(crate) area: String,
    pub(crate) parent: Option<LeafId>,
    pub(crate) position: u32,
    pub(crate) lineage: String,
    pub(crate) depth: u32,
    pub(crate) trashed_in: Option<LeafId>,
}

impl LeafRow {
    /// The stored parent as a `ParentRef`.
    pub(crate) fn parent_ref(&self) -> ParentRef {
        ParentRef::from_stored(self.parent, &self.area)
    }
}

/// The row of a leaf; `None` for an unknown leaf.
pub(crate) async fn leaf_row(
    exec: &mut Exec<'_>,
    leaf: LeafId,
) -> Result<Option<LeafRow>, StorageError> {
    let Some(row) = exec
        .fetch_optional(
            "SELECT site_group, area, parent_id, position, lineage, depth, trashed_in \
             FROM oxleaf_leaves WHERE id = $1",
            vec![leaf.into()],
        )
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(LeafRow {
        site_group: row.text("site_group")?,
        area: row.text("area")?,
        parent: rows::opt_leaf_id(&row, "parent_id")?,
        position: rows::number(&row, "position")?,
        lineage: row.text("lineage")?,
        depth: rows::number(&row, "depth")?,
        trashed_in: rows::opt_leaf_id(&row, "trashed_in")?,
    }))
}

/// The children outside the trash of one parent in one tree and area, as a condition over
/// `oxleaf_leaves` whose parameters are appended to `binds`.
fn siblings(binds: &mut Vec<Bind>, group: &str, area: &str, parent: Option<LeafId>) -> String {
    binds.push(group.into());
    let group = binds.len();
    binds.push(area.into());
    let area = binds.len();
    if let Some(parent) = parent {
        binds.push(parent.into());
    }
    format!(
        "site_group = ${group} AND area = ${area} AND {} AND trashed_in IS NULL",
        parent_clause(parent, area + 1)
    )
}

/// The number of children outside the trash of one parent.
pub(crate) async fn count_siblings(
    exec: &mut Exec<'_>,
    group: &str,
    area: &str,
    parent: Option<LeafId>,
) -> Result<u32, StorageError> {
    let mut binds = Vec::new();
    let condition = siblings(&mut binds, group, area, parent);
    let count = exec
        .fetch_optional(
            &format!("SELECT count(*) AS n FROM oxleaf_leaves WHERE {condition}"),
            binds,
        )
        .await?
        .map_or(Ok(0), |row| row.int("n"))?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Adds `delta` to the position of the children outside the trash of one parent whose position
/// is in `from..=to` (`to` `None`: no upper bound), and stamps their rows with `at`.
pub(crate) async fn shift_siblings(
    exec: &mut Exec<'_>,
    group: &str,
    area: &str,
    parent: Option<LeafId>,
    (from, to): (u32, Option<u32>),
    delta: i64,
    at: chrono::DateTime<chrono::Utc>,
) -> Result<(), StorageError> {
    let backend = exec.backend();
    let mut binds = Vec::new();
    let condition = siblings(&mut binds, group, area, parent);
    binds.push(delta.into());
    let delta = binds.len();
    binds.push(at.into());
    let at = binds.len();
    binds.push(from.into());
    let mut range = format!("position >= ${}", binds.len());
    if let Some(to) = to {
        binds.push(to.into());
        range.push_str(&format!(" AND position <= ${}", binds.len()));
    }
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET position = position + ${delta}, updated_at = {} \
             WHERE {condition} AND {range}",
            backend.time_param(at)
        ),
        binds,
    )
    .await?;
    Ok(())
}

/// Stamps the row of a leaf as touched by a structural write.
pub(crate) async fn touch_leaf(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    at: chrono::DateTime<chrono::Utc>,
) -> Result<(), StorageError> {
    let backend = exec.backend();
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET updated_at = {} WHERE id = $1",
            backend.time_param(2)
        ),
        vec![leaf.into(), at.into()],
    )
    .await?;
    Ok(())
}

// --- Creating a leaf (6.2) -----------------------------------------------------------------------

pub(crate) async fn create_leaf(exec: &mut Exec<'_>, new: NewLeaf) -> Result<(), StorageError> {
    let shared = exec.shared();
    let Some(group) = shared.sites.group(&new.site_group) else {
        return Err(StorageError::UnknownSite {
            site: new.site_group,
        });
    };
    if shared.schema.content_type(&new.content_type).is_none() {
        return Err(StorageError::UnknownContentType {
            content_type: new.content_type,
        });
    }
    let sites: Vec<String> = group
        .sites()
        .iter()
        .map(|site| site.handle().to_owned())
        .collect();

    lock_tree(exec, &new.site_group).await?;

    let parent_id = parent_leaf(new.parent);
    let (area, depth, lineage) = match new.parent {
        ParentRef::Leaf(parent) => {
            let row = leaf_row(exec, parent)
                .await?
                .ok_or(StorageError::NotFound {
                    leaf: Some(parent),
                    site: None,
                })?;
            if let Some(item) = row.trashed_in {
                return Err(StorageError::Trashed { leaf: parent, item });
            }
            if row.site_group != new.site_group {
                return Err(StorageError::CrossGroup {
                    leaf: new.id,
                    target_group: row.site_group,
                });
            }
            (
                row.area,
                row.depth + 1,
                format!("{}{}/", row.lineage, new.id),
            )
        }
        ParentRef::SiteRoot => ("site".to_owned(), 1, format!("{}/", new.id)),
        ParentRef::DataRoot => ("data".to_owned(), 1, format!("{}/", new.id)),
    };
    if depth > MAX_DEPTH {
        return Err(StorageError::TooDeep { depth });
    }
    if new.parent == ParentRef::SiteRoot
        && let Some(row) = exec
            .fetch_optional(
                "SELECT id FROM oxleaf_leaves WHERE site_group = $1 AND parent_id IS NULL \
                 AND area = 'site' AND trashed_in IS NULL",
                vec![new.site_group.as_str().into()],
            )
            .await?
    {
        return Err(StorageError::PathTaken {
            site: sites.first().cloned().unwrap_or_default(),
            path: "/".to_owned(),
            by: rows::leaf_id(&row, "id")?,
        });
    }

    // The position: `index` clamped to 0..=n among the siblings outside the trash.
    let mut binds: Vec<Bind> = vec![new.site_group.as_str().into(), area.as_str().into()];
    if let Some(parent) = parent_id {
        binds.push(parent.into());
    }
    let siblings = format!(
        "site_group = $1 AND area = $2 AND {} AND trashed_in IS NULL",
        parent_clause(parent_id, 3)
    );
    let count = exec
        .fetch_optional(
            &format!("SELECT count(*) AS n FROM oxleaf_leaves WHERE {siblings}"),
            binds.clone(),
        )
        .await?
        .map_or(Ok(0), |row| row.int("n"))?;
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    let index = new.index.map_or(count, |index| index.min(count));
    let at = StampColumns::of(&new.stamp).at;
    let backend = exec.backend();
    // Every scope without a row and without a leaf is current: record it before this leaf
    // exists (8.6).
    index_state::record_empty_scopes(exec, at).await?;
    if index < count {
        let n = binds.len();
        binds.push(index.into());
        binds.push(at.into());
        exec.execute(
            &format!(
                "UPDATE oxleaf_leaves SET position = position + 1, updated_at = {} \
                 WHERE {siblings} AND position >= ${}",
                backend.time_param(n + 2),
                n + 1
            ),
            binds,
        )
        .await?;
    }

    exec.execute(
        &format!(
            "INSERT INTO oxleaf_leaves (id, site_group, area, content_type, parent_id, position, \
             lineage, depth, trashed_in, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NULL, {t}, {t})",
            t = backend.time_param(9)
        ),
        vec![
            new.id.into(),
            new.site_group.as_str().into(),
            area.as_str().into(),
            new.content_type.as_str().into(),
            parent_id.into(),
            index.into(),
            lineage.into(),
            depth.into(),
            at.into(),
        ],
    )
    .await?;
    insert_placeholders(exec, new.id, &new.site_group, &new.content_type, &sites).await?;
    derived::leaf_created(exec, new.id, &sites, at).await?;
    bump_tree(exec, &new.site_group).await
}

/// One placeholder row per site: `state` `absent`, `status` `disabled`, `version` 0, the empty
/// title (6.2 step 4). Until the leaf has a localization, `title_site` is the row's own site.
async fn insert_placeholders(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    group: &str,
    content_type: &str,
    sites: &[String],
) -> Result<(), StorageError> {
    if sites.is_empty() {
        return Ok(());
    }
    let falsy = exec.backend().bool_literal(false);
    let values: Vec<String> = (0..sites.len())
        .map(|index| {
            let site = index + 4;
            format!(
                "($1, ${site}, $2, $3, 'absent', {falsy}, {falsy}, 'disabled', 0, '', '', ${site}, 0)"
            )
        })
        .collect();
    let mut binds: Vec<Bind> = vec![leaf.into(), group.into(), content_type.into()];
    binds.extend(sites.iter().map(|site| Bind::from(site.as_str())));
    exec.execute(
        &format!(
            "INSERT INTO oxleaf_localizations (leaf_id, site, site_group, content_type, state, \
             reachable, trashed, status, version, title, title_key, title_site, last_revision) \
             VALUES {}",
            values.join(", ")
        ),
        binds,
    )
    .await?;
    Ok(())
}

// --- Creating a localization (6.2) ---------------------------------------------------------------

pub(crate) async fn create_localization(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    new: NewLocalization,
) -> Result<Version, StorageError> {
    let shared = exec.shared();
    let Some(group) = lock_tree_of_leaf(exec, leaf).await? else {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: None,
        });
    };
    let mut rows = read_rows(exec, leaf, None, false).await?;
    let Some(first) = rows.first() else {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: None,
        });
    };
    if let Some(item) = first.trashed_in {
        return Err(StorageError::Trashed { leaf, item });
    }
    if !rows::in_group(shared, &group, site) {
        return Err(StorageError::UnknownSite {
            site: site.to_owned(),
        });
    }
    let (parent, lineage, content_type) = (
        first.parent,
        first.lineage.clone(),
        first.content_type.clone(),
    );
    let existing = rows.iter().position(|row| row.site == site);
    if existing.is_some_and(|index| rows[index].state != LocalizationState::Absent) {
        return Err(StorageError::AlreadyLocalized {
            leaf,
            site: site.to_owned(),
        });
    }
    let (parent_path, parent_reachable) = match parent {
        ParentRef::Leaf(parent) => {
            let row = exec
                .fetch_optional(
                    "SELECT state, path, reachable FROM oxleaf_localizations \
                     WHERE leaf_id = $1 AND site = $2",
                    vec![parent.into(), site.into()],
                )
                .await?;
            match row {
                Some(row) if row.text("state")? != LocalizationState::Absent.as_str() => (
                    row.opt_text("path")?.unwrap_or_default(),
                    row.bool("reachable")?,
                ),
                _ => {
                    return Err(StorageError::ParentNotLocalized {
                        parent,
                        site: site.to_owned(),
                    });
                }
            }
        }
        ParentRef::SiteRoot | ParentRef::DataRoot => (String::new(), true),
    };
    let slug = new.document.slug.clone();
    check_slug(&slug, parent == ParentRef::SiteRoot)?;
    let prepared = new.document.prepare()?;
    let path = path_of(parent, &parent_path, &slug);
    check_path(site, &path)?;
    check_path_free(exec, site, &path).await?;

    // Every check passed: write.
    let (title, title_key) = rows::title_of(shared, &content_type, &new.document.fields);
    let derived = Derived::of_draft(shared, &content_type, &new.document, &title);
    let stamp = StampColumns::of(&new.stamp);
    let backend = exec.backend();
    if existing.is_none() {
        insert_placeholders(exec, leaf, &group, &content_type, &[site.to_owned()]).await?;
    }
    let status = if parent_reachable {
        "draft"
    } else {
        "disabled"
    };
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET state = 'enabled', reachable = $3, slug = $4, \
             path = $5, status = $6, version = 1, title = $7, title_key = $8, title_site = $2, \
             draft_hash = $9, draft_updated_at = {t}, draft_actor_kind = $11, \
             draft_actor_id = $12, draft_actor_user_id = $13, draft_actor_name = $14, \
             draft_actor_token_name = $15, draft_derived = $16, created_at = {t} \
             WHERE leaf_id = $1 AND site = $2",
            t = backend.time_param(10)
        ),
        vec![
            leaf.into(),
            site.into(),
            parent_reachable.into(),
            slug.into(),
            path.into(),
            status.into(),
            title.as_str().into(),
            title_key.into(),
            prepared.hash.as_str().into(),
            stamp.at.into(),
            stamp.kind.into(),
            stamp.id.into(),
            stamp.user.into(),
            stamp.name.into(),
            stamp.token_name.into(),
            derived.digest().into(),
        ],
    )
    .await?;
    exec.execute(
        &format!(
            "INSERT INTO oxleaf_documents (leaf_id, site, variant, body, hash, bytes, written_at, \
             revision) VALUES ($1, $2, 'draft', {}, $4, $5, {}, NULL)",
            backend.json_param(3),
            backend.time_param(6)
        ),
        vec![
            leaf.into(),
            site.into(),
            Bind::Json(Some(prepared.envelope)),
            prepared.hash.into(),
            Bind::Int(Some(i64::try_from(prepared.bytes).unwrap_or(i64::MAX))),
            stamp.at.into(),
        ],
    )
    .await?;
    derived::draft_written(
        exec,
        leaf,
        site,
        &derived,
        Previous::Nothing,
        stamp.at,
        false,
    )
    .await?;
    // The leaf's own row is right; its subtree on the site follows its reachability (6.4).
    refresh_reachable(exec, site, &lineage, parent_reachable).await?;

    match existing {
        Some(index) => {
            let row = &mut rows[index];
            row.state = LocalizationState::Enabled;
            row.title = title;
        }
        None => rows.push(LocRow {
            site: site.to_owned(),
            state: LocalizationState::Enabled,
            title,
            title_site: site.to_owned(),
            ..rows[0].clone()
        }),
    }
    refresh_placeholders(exec, shared, leaf, &group, &rows).await?;
    bump_tree(exec, &group).await?;
    Ok(Version::FIRST)
}

// --- Reachable and status (6.4, 6.5) -------------------------------------------------------------

/// Recomputes `reachable`, and `status` where it changed, for every row on `site` of the subtree
/// whose top leaf has `lineage` (the trash included): a localization is reachable when its own
/// state is `enabled` and its parent's row on the site is reachable; `parent_reachable` is that
/// of the top leaf's parent (true for a root).
pub(crate) async fn refresh_reachable(
    exec: &mut Exec<'_>,
    site: &str,
    lineage: &str,
    parent_reachable: bool,
) -> Result<(), StorageError> {
    let rows = exec
        .fetch_all(
            "SELECT l.id, l.parent_id, c.state, c.reachable FROM oxleaf_leaves l \
             JOIN oxleaf_localizations c ON c.leaf_id = l.id AND c.site = $1 \
             WHERE l.lineage >= $2 AND l.lineage < $3 ORDER BY l.depth",
            vec![site.into(), lineage.into(), format!("{lineage}~").into()],
        )
        .await?;
    let mut reachable: HashMap<LeafId, bool> = HashMap::with_capacity(rows.len());
    let (mut now_reachable, mut now_unreachable) = (Vec::new(), Vec::new());
    for row in &rows {
        let id = rows::leaf_id(row, "id")?;
        let parent_ok = rows::opt_leaf_id(row, "parent_id")?
            .and_then(|parent| reachable.get(&parent).copied())
            .unwrap_or(parent_reachable);
        let value = parent_ok && row.text("state")? == LocalizationState::Enabled.as_str();
        reachable.insert(id, value);
        if value != row.bool("reachable")? {
            if value {
                now_reachable.push(id);
            } else {
                now_unreachable.push(id);
            }
        }
    }
    for (value, ids) in [(true, now_reachable), (false, now_unreachable)] {
        for chunk in ids.chunks(500) {
            let list: Vec<String> = (0..chunk.len()).map(|i| format!("${}", i + 3)).collect();
            let mut binds: Vec<Bind> = vec![site.into(), value.into()];
            binds.extend(chunk.iter().map(|id| Bind::from(*id)));
            exec.execute(
                &format!(
                    "UPDATE oxleaf_localizations SET reachable = $2, status = {} \
                     WHERE site = $1 AND leaf_id IN ({})",
                    status_case("$2", "draft_hash", "live_hash", "scheduled_hash"),
                    list.join(", ")
                ),
                binds,
            )
            .await?;
        }
    }
    Ok(())
}

// --- The display title of placeholders (4.5) -----------------------------------------------------

/// Gives the placeholders of a leaf its display title: the working draft's title on the first
/// site, in the group's site order, on which the leaf has a localization (`title_site` names
/// it); the empty title while it has none. `rows` are the leaf's rows as they stand after the
/// write. Writes nothing when the placeholders already carry it.
pub(crate) async fn refresh_placeholders(
    exec: &mut Exec<'_>,
    shared: &Shared,
    leaf: LeafId,
    group: &str,
    rows: &[LocRow],
) -> Result<(), StorageError> {
    let order: Vec<&str> = shared
        .sites
        .group(group)
        .map(|group| group.sites().iter().map(|site| site.handle()).collect())
        .unwrap_or_default();
    let fallback = order.iter().find_map(|site| {
        rows.iter()
            .find(|row| row.site == *site && row.state != LocalizationState::Absent)
            .map(|row| (row.title.as_str(), row.site.as_str()))
    });
    let stale = rows
        .iter()
        .filter(|row| row.state == LocalizationState::Absent)
        .any(|row| match fallback {
            Some((title, site)) => row.title != title || row.title_site != site,
            None => !row.title.is_empty() || row.title_site != row.site,
        });
    if !stale {
        return Ok(());
    }
    let placeholders: Vec<String> = rows
        .iter()
        .filter(|row| row.state == LocalizationState::Absent)
        .map(|row| row.site.clone())
        .collect();
    let (title, fallback_site) = match fallback {
        Some((title, site)) => {
            exec.execute(
                "UPDATE oxleaf_localizations SET title = $2, title_key = $3, title_site = $4 \
                 WHERE leaf_id = $1 AND state = 'absent'",
                vec![
                    leaf.into(),
                    title.into(),
                    rows::sort_key(title).into(),
                    site.into(),
                ],
            )
            .await?;
            (title, Some(site))
        }
        None => {
            exec.execute(
                "UPDATE oxleaf_localizations SET title = '', title_key = '', title_site = site \
                 WHERE leaf_id = $1 AND state = 'absent'",
                vec![leaf.into()],
            )
            .await?;
            ("", None)
        }
    };
    derived::placeholders_refreshed(exec, leaf, title, fallback_site, &placeholders).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_short_without_a_slash_and_empty_only_for_the_root() {
        assert!(check_slug("", true).is_ok());
        assert!(check_slug("about", true).is_err());
        assert!(check_slug("about", false).is_ok());
        assert_eq!(
            check_slug("", false),
            Err(StorageError::InvalidSlug {
                slug: String::new()
            })
        );
        assert!(check_slug("a/b", false).is_err());
        assert!(check_slug(&"s".repeat(255), false).is_ok());
        assert!(check_slug(&"s".repeat(256), false).is_err());
    }

    #[test]
    fn paths_follow_the_effective_slugs() {
        let parent = ParentRef::Leaf(LeafId::new());

        assert_eq!(path_of(ParentRef::SiteRoot, "", ""), "/");
        assert_eq!(path_of(ParentRef::DataRoot, "", "conf"), "/_data/conf");
        assert_eq!(path_of(parent, "/", "box"), "/box");
        assert_eq!(path_of(parent, "/box", "alpha"), "/box/alpha");
        assert!(check_path("s", &format!("/{}", "a".repeat(1023))).is_ok());
        assert_eq!(
            check_path("s", &format!("/{}", "a".repeat(1024))),
            Err(StorageError::PathTooLong {
                site: "s".to_owned(),
                bytes: 1025
            })
        );
    }
}

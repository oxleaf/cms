//! Where a new leaf goes: its parent, its place among the siblings, its slug and its path.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::slug::{self, SlugPlace};
use super::{TreeRoot, path_of};
use crate::action::Error;
use crate::id::LeafId;
use crate::schema::ParentKind;
use crate::site::Site;
use crate::storage::{LeafSummary, LocalizationState, ParentRef, StorageRead as _, Tx};

/// The most levels deep a leaf is: the home leaf and a child of `/_data` are level 1.
pub(super) const MAX_DEPTH: u32 = 32;

/// The parent of a leaf as an input names it: `Root` is the root that fits the leaf's content type
/// (the routable root for a routable type, `/_data` for a non-routable one), so an input never
/// names a root. In JSON `null` or a leaf id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Option<LeafId>", into = "Option<LeafId>")]
pub enum Parent {
    /// The root that fits the leaf's content type; `null` in JSON.
    #[default]
    Root,
    /// This parent leaf; its id in JSON.
    Leaf(LeafId),
}

impl Parent {
    /// The parent leaf; `None` for the root.
    #[must_use]
    pub const fn leaf(self) -> Option<LeafId> {
        match self {
            Parent::Root => None,
            Parent::Leaf(leaf) => Some(leaf),
        }
    }
}

impl From<Option<LeafId>> for Parent {
    fn from(leaf: Option<LeafId>) -> Parent {
        leaf.map_or(Parent::Root, Parent::Leaf)
    }
}

impl From<Parent> for Option<LeafId> {
    fn from(parent: Parent) -> Option<LeafId> {
        parent.leaf()
    }
}

/// A place in the sibling order of a parent, which all sites of the group share. `Before` and
/// `After` name a child of the same parent that is not in the trash and is not the placed leaf.
///
/// JSON: `"first"`, `"last"`, `{ "before": "<leaf id>" }` or `{ "after": "<leaf id>" }`. The
/// default is `last`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    /// `"first"`: before every sibling.
    First,
    /// `"last"`, the default: after every sibling.
    #[default]
    Last,
    /// `{ "before": "<leaf id>" }`: right before this sibling.
    Before(LeafId),
    /// `{ "after": "<leaf id>" }`: right after this sibling.
    After(LeafId),
}

/// What a new leaf asks of the tree: the tree part of a `CreateLeaf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewLeafPlace<'a> {
    /// The handle of the new leaf's content type.
    pub content_type: &'a str,
    /// The handle of the site the leaf is created on.
    pub site: &'a str,
    /// The parent the input names.
    pub parent: Parent,
    /// The place among the parent's children.
    pub position: Position,
    /// The slug the client gave; `None` derives one from `title`.
    pub slug: Option<&'a str>,
    /// The leaf's title, for the derived slug.
    pub title: &'a str,
}

/// Where a new leaf goes. The caller then writes the leaf, its localization and its document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The parent of the new leaf, as the input named it.
    pub parent: Parent,
    /// The current slug and the draft slug of the new localization.
    pub slug: String,
    /// The new localization's path.
    pub path: String,
    /// The parent as storage names it.
    pub(crate) parent_ref: ParentRef,
    /// The 0-based index among the siblings outside the trash.
    pub(crate) index: u32,
}

/// Checks where a new leaf goes, against the state the `Tx` sees, and gives its slug and path. It
/// first takes the row lock of the group's tree, so of two concurrent placements in one tree the
/// second checks after the first has committed. The checks, in order; the first failure ends it:
///
/// 1. `parent`, when given, is a leaf that exists (`NotFound`);
/// 2. the parent is not in the trash (`Conflict`, reason `parent_trashed`, details `{ parent, label }`);
/// 3. the parent belongs to the site group of `site` (`NotAllowedHere`, `other_site_group`);
/// 4. a routable content type does not go under a non-routable parent (`NotAllowedHere`,
///    `mixed_routability`); a non-routable one may go under either kind (an owned child leaf);
/// 5. a parent leaf allows the content type as a child (`child_type_not_allowed`); without one, a
///    routable type needs a tree without a home leaf outside the trash (`home_exists`);
/// 6. `position` names a valid sibling (`NotAllowedHere`, `not_a_sibling`);
/// 7. a parent leaf is enabled on `site` (`Conflict`, `parent_not_enabled`, details `{ sites }`);
/// 8. the new leaf is at most 32 levels deep (`NotAllowedHere`, `too_deep`);
/// 9. the slug: the empty string for the home leaf; a given slug normalized and checked; else one
///    derived from the title (`ValidationFailed` with a problem on `@slug`).
///
/// # Errors
///
/// The errors of the checks; `NotFound` for an unknown site; `InvalidInput` (`unknown_content_type`)
/// for a content type the schema description does not know; the storage errors of the reads.
pub async fn place_new(tx: &mut Tx, new: NewLeafPlace<'_>) -> Result<Placement, Error> {
    let shared = tx.shared();
    let Some(site) = shared.sites.site(new.site) else {
        return Err(Error::not_found("site", new.site));
    };
    let Some(def) = shared.schema.content_type(new.content_type) else {
        return Err(unknown_content_type(new.content_type));
    };
    crate::storage::lock_tree(&mut tx.exec(), site.site_group()).await?;
    let parent = match new.parent {
        Parent::Root => None,
        Parent::Leaf(leaf) => Some(parent_on(tx, leaf, site).await?),
    };
    let parent_ref = match &parent {
        Some(row) => ParentRef::Leaf(row.id),
        None => TreeRoot::for_routable(def.routable).parent_ref(),
    };
    let siblings = tx
        .find(&slug::children(site.handle(), parent_ref, true))
        .await?
        .summaries;

    match &parent {
        Some(row) => {
            if def.routable
                && shared
                    .schema
                    .content_type(&row.content_type)
                    .is_some_and(|parent_def| !parent_def.routable)
            {
                return Err(Error::not_allowed_here(
                    "mixed_routability",
                    json!({}),
                    format!(
                        "A {} leaf cannot go under a {} leaf: a page never goes under a leaf \
                         without a URL.",
                        def.handle, row.content_type
                    ),
                ));
            }
            if !shared
                .schema
                .allows_child(ParentKind::Leaf(&row.content_type), new.content_type)
            {
                return Err(Error::not_allowed_here(
                    "child_type_not_allowed",
                    json!({}),
                    format!(
                        "A {} leaf does not allow a {} child.",
                        row.content_type, def.handle
                    ),
                ));
            }
        }
        None if def.routable && !siblings.is_empty() => {
            return Err(Error::not_allowed_here(
                "home_exists",
                json!({}),
                format!(
                    "The tree of {} already has a home leaf; give a parent.",
                    site.site_group()
                ),
            ));
        }
        None => {}
    }
    let index = match new.position {
        Position::First => 0,
        Position::Last => siblings.len(),
        Position::Before(sibling) => sibling_index(&siblings, sibling)?,
        Position::After(sibling) => sibling_index(&siblings, sibling)? + 1,
    };
    if let Some(row) = &parent
        && !(row.state == LocalizationState::Enabled && row.reachable)
    {
        return Err(Error::conflict(
            "parent_not_enabled",
            json!({ "sites": [site.handle()] }),
            format!("The parent {} is not enabled on {}.", row.id, site.handle()),
        ));
    }
    let depth = parent.as_ref().map_or(1, |row| row.depth + 1);
    if depth > MAX_DEPTH {
        return Err(Error::not_allowed_here(
            "too_deep",
            json!({}),
            format!("A leaf is at most {MAX_DEPTH} levels deep."),
        ));
    }

    let parent_path = parent
        .as_ref()
        .and_then(|row| row.path.clone())
        .unwrap_or_default();
    let slug = if parent_ref == ParentRef::SiteRoot {
        slug::home(new.slug)
    } else {
        let place = SlugPlace {
            sites: &shared.sites,
            site,
            routable: def.routable,
            parent: parent_ref,
            parent_path: &parent_path,
            taken: siblings
                .iter()
                .filter(|sibling| sibling.state != LocalizationState::Absent)
                .filter_map(|sibling| sibling.slug.clone())
                .collect(),
            below: Vec::new(),
        };
        match new.slug {
            Some(given) => place.given(given),
            None => place.derived(new.title, new.content_type),
        }
    }
    .map_err(|problem| Error::validation_failed(vec![problem]))?;
    let path = path_of(parent_ref, &parent_path, &slug);
    Ok(Placement {
        parent: new.parent,
        slug,
        path,
        parent_ref,
        index: u32::try_from(index).unwrap_or(u32::MAX),
    })
}

/// The slug and the path of the first localization of an existing leaf on a site, which `row`, the
/// leaf's placeholder on that site, names: for the home leaf the empty string (a given slug other
/// than `""` fails check 1); a given slug normalized and checked (checks 2 to 7); else one derived
/// from `base`, the leaf's current slug on another site, with a numeric suffix where checks 5 and
/// 7 need one. It first takes the row lock of the group's tree.
///
/// # Errors
///
/// `ValidationFailed` with one problem on `@slug`; `NotFound` for an unknown site; the storage
/// errors of the reads.
pub(crate) async fn first_slug(
    tx: &mut Tx,
    row: &LeafSummary,
    given: Option<&str>,
    base: &str,
) -> Result<(String, String), Error> {
    let shared = tx.shared();
    let Some(site) = shared.sites.site(&row.site) else {
        return Err(Error::not_found("site", row.site.as_str()));
    };
    crate::storage::lock_tree(&mut tx.exec(), site.site_group()).await?;
    let parent_path = match row.parent {
        ParentRef::Leaf(parent) => tx
            .head(parent, site.handle())
            .await?
            .and_then(|parent| parent.path)
            .unwrap_or_default(),
        ParentRef::SiteRoot | ParentRef::DataRoot => String::new(),
    };
    let slug = if row.parent == ParentRef::SiteRoot {
        slug::home(given)
    } else {
        let routable = match shared.schema.content_type(&row.content_type) {
            Some(def) => def.routable,
            None => row.parent != ParentRef::DataRoot && !parent_path.starts_with("/_data/"),
        };
        let place = SlugPlace {
            sites: &shared.sites,
            site,
            routable,
            parent: row.parent,
            parent_path: &parent_path,
            taken: tx
                .find(&slug::children(site.handle(), row.parent, false))
                .await?
                .summaries
                .into_iter()
                .filter(|sibling| sibling.id != row.id)
                .filter_map(|sibling| sibling.slug)
                .collect(),
            below: Vec::new(),
        };
        match given {
            Some(given) => place.given(given),
            None => place.derived_from(base, &row.content_type),
        }
    }
    .map_err(|problem| Error::validation_failed(vec![problem]))?;
    let path = path_of(row.parent, &parent_path, &slug);
    Ok((slug, path))
}

/// The `InvalidInput` of a content type the schema description does not know.
pub(crate) fn unknown_content_type(content_type: &str) -> Error {
    Error::invalid_input(
        "/content_type",
        "unknown_content_type",
        format!("There is no content type {content_type}."),
    )
}

/// The parent leaf's row on `site`, after checks 1 to 3.
async fn parent_on(tx: &mut Tx, leaf: LeafId, site: &Site) -> Result<LeafSummary, Error> {
    let rows = tx.localizations(leaf).await?;
    let Some(first) = rows.first() else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    if first.trashed_in.is_some() {
        return Err(Error::conflict(
            "parent_trashed",
            json!({ "parent": leaf, "label": first.title }),
            format!("The parent {leaf} is in the trash."),
        ));
    }
    if first.site_group != site.site_group() {
        return Err(Error::not_allowed_here(
            "other_site_group",
            json!({}),
            format!(
                "The parent {leaf} belongs to another site group than {}.",
                site.handle()
            ),
        ));
    }
    rows.into_iter()
        .find(|row| row.site == site.handle())
        .ok_or_else(|| Error::not_found("leaf", leaf.to_string()))
}

/// The index of a sibling in the order, or `NotAllowedHere` with reason `not_a_sibling`.
pub(super) fn sibling_index(siblings: &[LeafSummary], sibling: LeafId) -> Result<usize, Error> {
    siblings
        .iter()
        .position(|row| row.id == sibling)
        .ok_or_else(|| {
            Error::not_allowed_here(
                "not_a_sibling",
                json!({}),
                format!(
                    "The position names {sibling}, which is no child of the parent outside the \
                     trash."
                ),
            )
        })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn a_position_has_the_wire_forms_of_the_catalogue() {
        let leaf = LeafId::new();
        for (position, wire) in [
            (Position::First, json!("first")),
            (Position::Last, json!("last")),
            (Position::Before(leaf), json!({ "before": leaf })),
            (Position::After(leaf), json!({ "after": leaf })),
        ] {
            assert_eq!(serde_json::to_value(position).expect("serializes"), wire);
            assert_eq!(
                serde_json::from_value::<Position>(wire).expect("decodes"),
                position
            );
        }
        assert_eq!(Position::default(), Position::Last);
        assert!(serde_json::from_value::<Position>(json!("middle")).is_err());
    }

    #[test]
    fn a_parent_is_null_for_the_root_or_a_leaf_id() {
        let leaf = LeafId::new();
        assert_eq!(
            serde_json::to_value(Parent::Root).expect("serializes"),
            Value::Null
        );
        assert_eq!(
            serde_json::to_value(Parent::Leaf(leaf)).expect("serializes"),
            json!(leaf)
        );
        assert_eq!(
            serde_json::from_value::<Parent>(Value::Null).expect("decodes"),
            Parent::Root
        );
        assert_eq!(Parent::from(Some(leaf)).leaf(), Some(leaf));
    }
}

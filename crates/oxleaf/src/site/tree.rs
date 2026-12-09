//! The tree of a site group: its two roots, slugs and paths, and where a new leaf goes.
//!
//! Every site group has one tree. A leaf is one position in it, with one identifier, content type,
//! parent and place among its siblings for every site of the group; only its slug, and so its path,
//! differs per site. The tree has two roots that are not leaves: the routable root, which holds at
//! most the home leaf at `/`, and the system node `/_data`, which holds non-routable leaves.
//!
//! Other modules call the tree inside the transaction of their action: [`place_new`] checks where
//! a new leaf goes and gives its slug and path, [`check_slug`] checks a slug for an existing leaf,
//! [`apply_slug`] makes a saved slug the current one and recomputes the paths below it,
//! [`plan_move`] and [`move_leaf`] check and write a move of a leaf with its subtree, and
//! [`reorder`] places a leaf among its siblings. [`panel_paths`] resolves the paths of a site
//! group's panels to leaves.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod moves;
mod place;
mod slug;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization as _;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory as _};

pub(crate) use self::moves::depth_first;
pub use self::moves::{MovePlan, move_leaf, plan_move, reattach, reorder};
pub(crate) use self::moves::{
    Planned as PlannedMove, Reordering, plan as plan_checked_move, plan_reorder, reattach_at,
    write as write_move, write_reorder,
};
pub use self::place::{NewLeafPlace, Parent, Placement, Position, place_new};
pub(crate) use self::place::{first_slug, unknown_content_type};
pub(crate) use self::slug::apply_at as apply_slug_at;
pub(crate) use self::slug::descendants as descendants_on;
pub(crate) use self::slug::taken as slug_taken;
pub use self::slug::{apply_slug, check_slug};
use super::Site;
use crate::storage::ParentRef;
/// One path that a slug change or a move changed: storage's type.
pub use crate::storage::PathChange;

/// The most characters a slug has.
pub const MAX_SLUG_CHARS: usize = 100;

/// The most characters a path has.
pub const MAX_PATH_CHARS: usize = 1024;

/// One of the two roots of a site group's tree. Neither is a leaf, nor a row a read returns.
///
/// - `Routable` holds at most one leaf: the home leaf, whose path is `/` on every site.
/// - `Data` is the system node `/_data`: any number of non-routable leaves.
///
/// Its wire form is `"routable"` or `"data"`: the `root` input of `tree_list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TreeRoot {
    /// `routable`: the root that holds the home leaf.
    Routable,
    /// `data`: the system node `/_data`, which holds non-routable leaves.
    Data,
}

impl TreeRoot {
    /// The wire form: `routable` or `data`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TreeRoot::Routable => "routable",
            TreeRoot::Data => "data",
        }
    }

    /// The root that fits a content type: the routable root for a routable type, `/_data` for a
    /// non-routable one.
    #[must_use]
    pub const fn for_routable(routable: bool) -> TreeRoot {
        if routable {
            TreeRoot::Routable
        } else {
            TreeRoot::Data
        }
    }

    /// How storage names the root as a parent.
    pub(crate) const fn parent_ref(self) -> ParentRef {
        match self {
            TreeRoot::Routable => ParentRef::SiteRoot,
            TreeRoot::Data => ParentRef::DataRoot,
        }
    }
}

/// Turns text into a slug: the result is a valid slug (`^[a-z0-9]+(-[a-z0-9]+)*$`, at most 100
/// characters) or the empty string.
///
/// 1. Lowercase every character with Unicode's default case mapping (locale-independent).
/// 2. Replace `ß` by `ss`, `æ` by `ae`, `œ` by `oe`, `ø` by `o`, `đ` and `ð` by `d`, `þ` by `th`,
///    `ł` by `l`, `ħ` by `h`, `ı` by `i`, `ĳ` by `ij`, `ŋ` by `n`, `ĸ` by `k` and `ſ` by `s`.
/// 3. Decompose to Unicode normalization form NFD and remove every non-spacing mark (Mn).
/// 4. Replace every run of characters outside `[a-z0-9]` with one `-`.
/// 5. Remove leading and trailing `-`.
/// 6. Keep the first 100 characters and remove trailing `-` again.
///
/// Transliteration does not depend on a locale: diacritics are stripped (`ü` becomes `u`) and
/// scripts other than Latin become hyphens.
///
/// ```
/// use oxleaf::site::tree::slugify;
///
/// assert_eq!(slugify("Straße & Ærø"), "strasse-aero");
/// assert_eq!(slugify("日本語"), "");
/// ```
#[must_use]
pub fn slugify(input: &str) -> String {
    let normalized = normalize(input);
    match normalized.char_indices().nth(MAX_SLUG_CHARS) {
        Some((cut, _)) => normalized[..cut].trim_end_matches('-').to_owned(),
        None => normalized,
    }
}

/// Steps 1 to 5 of [`slugify`], without the cut to 100 characters: how a slug that a client gives
/// is normalized before it is checked.
pub(crate) fn normalize(input: &str) -> String {
    let mut replaced = String::with_capacity(input.len());
    for c in input.to_lowercase().chars() {
        match c {
            'ß' => replaced.push_str("ss"),
            'æ' => replaced.push_str("ae"),
            'œ' => replaced.push_str("oe"),
            'ø' => replaced.push('o'),
            'đ' | 'ð' => replaced.push('d'),
            'þ' => replaced.push_str("th"),
            'ł' => replaced.push('l'),
            'ħ' => replaced.push('h'),
            'ı' => replaced.push('i'),
            'ĳ' => replaced.push_str("ij"),
            'ŋ' => replaced.push('n'),
            'ĸ' => replaced.push('k'),
            'ſ' => replaced.push('s'),
            c => replaced.push(c),
        }
    }
    let mut slug = String::with_capacity(replaced.len());
    let mut gap = false;
    for c in replaced
        .nfd()
        .filter(|c| c.general_category() != GeneralCategory::NonspacingMark)
    {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !slug.is_empty() {
                slug.push('-');
            }
            gap = false;
            slug.push(c);
        } else {
            gap = true;
        }
    }
    slug
}

/// Whether a slug is valid: it matches `^[a-z0-9]+(-[a-z0-9]+)*$`. Its length is checked apart.
pub(crate) fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The path of a leaf on a site from its slug and its parent:
///
/// | Leaf | Path |
/// |---|---|
/// | The home leaf (its parent is the routable root) | `/` |
/// | A non-routable leaf under `/_data` | `/_data/` + slug |
/// | A child of the home leaf (whose path is `/`) | `/` + slug |
/// | Any other leaf | the parent's path + `/` + slug |
///
/// `parent_path` is the parent leaf's path on the site; it is not read for the two roots.
pub(crate) fn path_of(parent: ParentRef, parent_path: &str, slug: &str) -> String {
    match parent {
        ParentRef::SiteRoot => "/".to_owned(),
        ParentRef::DataRoot => format!("/_data/{slug}"),
        ParentRef::Leaf(_) if parent_path == "/" => format!("/{slug}"),
        ParentRef::Leaf(_) => format!("{parent_path}/{slug}"),
    }
}

/// The leaves at the paths of a site group's panels, from the state the `Tx` sees: `leaf_at`
/// answers the leaf, not in the trash, whose current path on the first site of the group (in group
/// order) is the path. Every path the group's panels name is resolved at once, so the answer stays
/// as it was read when the `Tx` writes afterwards.
///
/// # Errors
///
/// The storage errors of the read.
pub async fn panel_paths(
    tx: &mut crate::storage::Tx,
    site_group: &str,
) -> Result<impl crate::schema::PanelPaths + use<>, crate::action::Error> {
    Ok(super::panel_paths::load(&mut tx.exec(), site_group).await?)
}

/// The absolute URL of a leaf at `path` on `site` (`Site::url`), or `None` for a non-routable leaf,
/// which has a path and no URL.
pub(crate) fn url_of(site: &Site, routable: bool, path: &str) -> Option<String> {
    routable.then(|| site.url(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::LeafId;

    #[test]
    fn the_wire_forms_of_the_roots_are_lowercase() {
        for root in [TreeRoot::Routable, TreeRoot::Data] {
            assert_eq!(
                serde_json::to_value(root).expect("serializes"),
                serde_json::Value::from(root.as_str())
            );
        }
        assert_eq!(TreeRoot::Routable.parent_ref(), ParentRef::SiteRoot);
        assert_eq!(TreeRoot::Data.parent_ref(), ParentRef::DataRoot);
        assert_eq!(TreeRoot::for_routable(false), TreeRoot::Data);
    }

    #[test]
    fn a_client_slug_is_normalized_without_the_cut() {
        assert_eq!(normalize("My Post!"), "my-post");
        assert_eq!(normalize(&"a".repeat(101)).len(), 101);
        assert_eq!(normalize("!!!"), "");
    }

    #[test]
    fn a_slug_is_valid_only_in_kebab_case() {
        assert!(is_valid_slug("over-ons"));
        assert!(is_valid_slug("0-1"));
        for invalid in ["", "-a", "a-", "a--b", "A", "a b", "ü"] {
            assert!(!is_valid_slug(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn paths_follow_the_parent() {
        let leaf = ParentRef::Leaf(LeafId::new());
        assert_eq!(path_of(ParentRef::SiteRoot, "", ""), "/");
        assert_eq!(
            path_of(ParentRef::DataRoot, "", "settings"),
            "/_data/settings"
        );
        assert_eq!(path_of(leaf, "/", "about"), "/about");
        assert_eq!(path_of(leaf, "/about", "team"), "/about/team");
        assert_eq!(
            path_of(leaf, "/_data/lists", "colours"),
            "/_data/lists/colours"
        );
    }
}

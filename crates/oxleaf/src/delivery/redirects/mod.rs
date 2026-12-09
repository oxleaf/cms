//! Redirects: a path of one site answered with a 301 or 302, to a leaf or to a URL.
//!
//! A redirect is stored in `oxleaf_redirects`, one row per site and normalized `from` path. The
//! actions [`CreateRedirect`], [`UpdateRedirect`] and [`DeleteRedirect`] manage the manual ones,
//! and [`RedirectList`] (`redirect_list`) lists the redirects of a site. The site handler asks the
//! lookup for a path no leaf answers: a leaf target answers at the leaf's current path whenever the
//! leaf is in the tree and enabled on the site, an absolute URL as it is, and a path on the site
//! follows the site's own redirects over at most [`REDIRECT_MAX_HOPS`] hops, so a chain is one
//! response. An action that changes a published path calls [`record_path_changes`], which writes
//! the automatic redirects to the leaf; a purge calls [`remove_for_leaves`].

mod actions;
mod automatic;
mod list;
mod lookup;
pub(crate) mod store;

use std::borrow::Cow;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

pub use self::actions::{CreateRedirect, DeleteRedirect, DeletedRedirect, UpdateRedirect};
pub use self::automatic::{
    PathChangeOutcome, RedirectChange, record_path_changes, remove_for_leaves,
};
pub(crate) use self::automatic::{Recorded, descendants, published, record_at};
pub use self::list::{RedirectLeaf, RedirectList, RedirectListItem};
pub(crate) use self::lookup::{Lookup, lookup};
pub use super::handler::RedirectStatus;
use crate::id::{LeafId, RedirectId};

/// The most redirects of a site that one answer follows from a path target, and that the check of
/// a new redirect follows to find a loop.
pub const REDIRECT_MAX_HOPS: usize = 5;

/// The most characters of a stored `from` path and of a target URL.
pub(crate) const MAX_PATH_CHARS: usize = 2000;

/// The message keys of the redirect rules, with their English and Dutch texts.
pub(crate) mod keys {
    /// "Start the path with /." / "Begin het pad met /."
    pub(crate) const FROM_FORMAT: &str = "redirect.fromFormat";
    /// "Enter a path without a query string or spaces." / "Voer een pad in zonder querystring of
    /// spaties."
    pub(crate) const FROM_INVALID: &str = "redirect.fromInvalid";
    /// "A page already uses this path." / "Een pagina gebruikt dit pad al."
    pub(crate) const PATH_IN_USE: &str = "redirect.pathInUse";
    /// "A redirect from this path already exists." / "Er bestaat al een doorverwijzing vanaf dit
    /// pad."
    pub(crate) const DUPLICATE: &str = "redirect.duplicate";
    /// "Choose a page, or enter a path or a full URL starting with http:// or https://." / "Kies
    /// een pagina, of voer een pad of een volledige URL in die begint met http:// of https://."
    pub(crate) const TARGET_INVALID: &str = "redirect.targetInvalid";
    /// "This redirect would point to itself." / "Deze doorverwijzing zou naar zichzelf verwijzen."
    pub(crate) const SELF: &str = "redirect.self";
}

/// A redirect of one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Redirect {
    /// The identifier of the redirect.
    pub id: RedirectId,
    /// The site handle.
    pub site: String,
    /// The path within the site, normalized: no trailing slash except for `/`.
    pub from: String,
    /// Where the redirect leads.
    pub to: RedirectTarget,
    /// 301 or 302, as a number.
    #[serde(rename = "type")]
    pub status: RedirectStatus,
    /// How the redirect came to be: written when a published path changed, or by hand.
    pub origin: RedirectOrigin,
    /// When the redirect was created.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub created_at: Timestamp,
    /// When the redirect was last changed.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub updated_at: Timestamp,
}

/// Where a redirect leads: a leaf, resolved on the redirect's site when it answers, or a URL, a
/// path within the site or an absolute `http` or `https` URL. JSON: `{ "leaf": "<id>" }` or
/// `{ "url": "<path or URL>" }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RedirectTarget {
    /// A leaf of the site's group.
    Leaf(LeafId),
    /// A path within the site (`/contact`, with an optional query and fragment) or an absolute
    /// URL.
    Url(String),
}

impl RedirectTarget {
    /// The JSON form: `{ "leaf": "<id>" }` or `{ "url": "<path or URL>" }`.
    pub(crate) fn json(&self) -> serde_json::Value {
        match self {
            RedirectTarget::Leaf(leaf) => serde_json::json!({ "leaf": leaf }),
            RedirectTarget::Url(url) => serde_json::json!({ "url": url }),
        }
    }
}

/// How a redirect came to be. JSON: `"automatic"` or `"manual"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RedirectOrigin {
    /// Written when a published path changed.
    Automatic,
    /// Written through `CreateRedirect`.
    Manual,
}

impl RedirectOrigin {
    /// The stored and wire form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RedirectOrigin::Automatic => "automatic",
            RedirectOrigin::Manual => "manual",
        }
    }

    /// The origin of its stored form.
    pub(crate) fn from_stored(text: &str) -> Option<RedirectOrigin> {
        match text {
            "automatic" => Some(RedirectOrigin::Automatic),
            "manual" => Some(RedirectOrigin::Manual),
            _ => None,
        }
    }
}

impl RedirectStatus {
    /// The status of a code: 301 or 302.
    #[must_use]
    pub const fn from_code(code: i64) -> Option<RedirectStatus> {
        match code {
            301 => Some(RedirectStatus::Permanent),
            302 => Some(RedirectStatus::Temporary),
            _ => None,
        }
    }
}

/// 301 when a redirect's type is not given.
impl Default for RedirectStatus {
    fn default() -> RedirectStatus {
        RedirectStatus::Permanent
    }
}

/// The number 301 or 302.
impl Serialize for RedirectStatus {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(self.code())
    }
}

/// The number 301 or 302; any other value is refused.
impl<'de> Deserialize<'de> for RedirectStatus {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = i64::deserialize(deserializer)?;
        RedirectStatus::from_code(code).ok_or_else(|| {
            serde::de::Error::invalid_value(
                serde::de::Unexpected::Signed(code),
                &"the redirect type 301 or 302",
            )
        })
    }
}

/// `{ "type": "integer", "enum": [301, 302] }`.
impl schemars::JsonSchema for RedirectStatus {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "RedirectStatus".into()
    }

    fn schema_id() -> Cow<'static, str> {
        "oxleaf::delivery::RedirectStatus".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "integer", "enum": [301, 302] })
    }
}

/// A `from` path as it is stored: one trailing slash removed, except from `/`.
pub(crate) fn normalize_from(from: &str) -> String {
    match from.strip_suffix('/') {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => from.to_owned(),
    }
}

/// A path target without its query and fragment.
pub(crate) fn path_part(url: &str) -> &str {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    &url[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_trailing_slash_is_removed_except_from_the_root() {
        assert_eq!(normalize_from("/promo/"), "/promo");
        assert_eq!(normalize_from("/promo"), "/promo");
        assert_eq!(normalize_from("/"), "/");
        assert_eq!(normalize_from("/a//"), "/a/");
        assert_eq!(normalize_from("promo/"), "promo");
    }

    #[test]
    fn the_path_part_ends_at_the_query_or_the_fragment() {
        assert_eq!(path_part("/x?a=1"), "/x");
        assert_eq!(path_part("/diensten#top"), "/diensten");
        assert_eq!(path_part("/a#b?c"), "/a");
        assert_eq!(path_part("/plain"), "/plain");
    }

    #[test]
    fn the_type_is_a_number_and_the_target_has_one_member() {
        assert_eq!(
            serde_json::to_value(RedirectStatus::Temporary).ok(),
            Some(serde_json::json!(302))
        );
        assert!(serde_json::from_value::<RedirectStatus>(serde_json::json!(307)).is_err());
        assert_eq!(
            serde_json::from_value::<RedirectStatus>(serde_json::json!(301)).ok(),
            Some(RedirectStatus::Permanent)
        );
        assert!(
            serde_json::from_value::<RedirectTarget>(
                serde_json::json!({ "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10", "url": "/x" })
            )
            .is_err()
        );
        assert!(serde_json::from_value::<RedirectTarget>(serde_json::json!({})).is_err());
        assert_eq!(
            serde_json::from_value::<RedirectTarget>(serde_json::json!({ "url": "/x" })).ok(),
            Some(RedirectTarget::Url("/x".to_owned()))
        );
    }
}

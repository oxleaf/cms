//! Leaf props: the one data shape every renderer gets, and its JSON form.
//!
//! Every type here implements `serde::Serialize`, and the serialized form is the JSON form a
//! JavaScript renderer reads: snake case keys in the order of the struct, times as RFC 3339 UTC
//! strings, every declared field present.

use std::collections::BTreeMap;

use laravel::time::Timestamp;
use serde::ser::{SerializeMap, SerializeStruct};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::plan::PropsPlan;
use super::renderer::PreviewMode;
use super::richtext::RichText;
use crate::id::LeafId;

/// An asset as leaf props carry it: the JSON form of `oxleaf::asset::ResolvedAsset`.
pub type AssetRef = crate::asset::ResolvedAsset;

/// One transform of an image as leaf props carry it: the JSON form of
/// `oxleaf::asset::ResolvedTransform`.
pub type TransformRef = crate::asset::ResolvedTransform;

/// The props of one page: what a renderer turns into a response.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LeafProps {
    pub leaf: LeafMeta,
    pub fields: PropMap,
    pub site: SiteProps,
    pub alternates: Vec<Alternate>,
    pub ancestors: Vec<LeafRef>,
    pub seo: SeoProps,
    /// One entry per registered layout leaf; `None` where no leaf answers.
    pub layout: BTreeMap<String, Option<LeafData>>,
    /// What the props extensions returned, merged in registration order.
    pub data: Map<String, Value>,
    /// `None` outside preview.
    pub preview: Option<PreviewInfo>,
}

/// What a page knows about its own leaf.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LeafMeta {
    pub id: LeafId,
    /// The content type handle.
    pub content_type: String,
    /// The title of the variant that is rendered; `""` when empty.
    pub title: String,
    pub slug: String,
    /// The path within the site.
    pub path: String,
    /// The link to the leaf as the current page carries it; `None` for a non-routable leaf.
    pub href: Option<String>,
    /// The absolute URL; `None` for a non-routable leaf.
    pub url: Option<String>,
    /// When the live version was published; `None` without a live version.
    #[serde(serialize_with = "crate::time::serialize_option")]
    pub published_at: Option<Timestamp>,
}

/// One leaf's data without the page members: a layout leaf.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LeafData {
    pub leaf: LeafMeta,
    pub fields: PropMap,
}

/// The site of the request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SiteProps {
    pub handle: String,
    pub name: String,
    pub locale: String,
    /// The site group's handle.
    pub group: String,
    /// The absolute URL of the site's root: origin, prefix and `/`.
    pub url: String,
}

/// One site of the leaf's group on which the leaf answers its path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Alternate {
    pub site: String,
    pub name: String,
    pub locale: String,
    pub url: String,
    /// The site of the request.
    pub current: bool,
}

/// The props of the not-found page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NotFoundProps {
    pub site: SiteProps,
    pub layout: BTreeMap<String, Option<LeafData>>,
}

/// A resolved leaf reference. `fields` holds the target's fields at the first level of
/// resolution and is `None` at the second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeafRef {
    pub id: LeafId,
    pub content_type: String,
    pub title: String,
    /// `None` for a non-routable leaf.
    pub href: Option<String>,
    pub fields: Option<PropMap>,
}

/// A resolved link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LinkValue {
    /// A link to a routable leaf that resolves on the site.
    Page {
        href: String,
        text: Option<String>,
        new_tab: bool,
        leaf: LinkedLeaf,
    },
    Url {
        href: String,
        text: Option<String>,
        new_tab: bool,
    },
    /// `href` is `mailto:` and the address.
    Email {
        href: String,
        text: Option<String>,
        new_tab: bool,
        email: String,
    },
    /// `href` is `tel:` and the digits, with a leading `+` kept.
    Phone {
        href: String,
        text: Option<String>,
        new_tab: bool,
        phone: String,
    },
}

/// The leaf a link of type `page` points at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkedLeaf {
    pub id: LeafId,
    pub content_type: String,
    pub title: String,
}

/// Field values in schema declaration order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropMap {
    entries: Vec<(String, PropValue)>,
}

impl PropMap {
    /// The value of a field.
    #[must_use]
    pub fn get(&self, handle: &str) -> Option<&PropValue> {
        self.entries
            .iter()
            .find(|(key, _)| key == handle)
            .map(|(_, value)| value)
    }

    /// The fields in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &PropValue)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_str(), value))
    }

    /// The number of fields.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True without fields.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn push(&mut self, handle: String, value: PropValue) {
        self.entries.push((handle, value));
    }
}

impl Serialize for PropMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.entries.len()))?;
        for (key, value) in &self.entries {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// A map read from JSON holds every value as [`PropValue::Plain`]: it serializes back to the same
/// JSON. That is how resolved references sent by a client read.
impl<'de> Deserialize<'de> for PropMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let object = Map::<String, Value>::deserialize(deserializer)?;
        Ok(PropMap {
            entries: object
                .into_iter()
                .map(|(key, value)| (key, PropValue::Plain(value)))
                .collect(),
        })
    }
}

/// The props value of one field.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PropValue {
    /// Text, number, boolean, date-time, email, select and multi-select: the stored JSON value.
    Plain(Value),
    /// A single relation.
    Leaf(Option<LeafRef>),
    /// A multiple relation.
    Leaves(Vec<LeafRef>),
    /// A single asset.
    Asset(Option<AssetRef>),
    /// A multiple asset field.
    Assets(Vec<AssetRef>),
    Link(Option<LinkValue>),
    RichText(Option<RichText>),
    Blocks(Vec<BlockProps>),
    Struct(PropMap),
    List(Vec<ItemProps>),
}

impl Serialize for PropValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            PropValue::Plain(value) => value.serialize(serializer),
            PropValue::Leaf(leaf) => leaf.serialize(serializer),
            PropValue::Leaves(leaves) => leaves.serialize(serializer),
            PropValue::Asset(asset) => asset.serialize(serializer),
            PropValue::Assets(assets) => assets.serialize(serializer),
            PropValue::Link(link) => link.serialize(serializer),
            PropValue::RichText(doc) => doc.serialize(serializer),
            PropValue::Blocks(blocks) => blocks.serialize(serializer),
            PropValue::Struct(fields) => fields.serialize(serializer),
            PropValue::List(items) => items.serialize(serializer),
        }
    }
}

/// One block: JSON `{ "_uid", "_type", …fields }`.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockProps {
    pub uid: Uuid,
    pub block_type: String,
    pub fields: PropMap,
}

impl Serialize for BlockProps {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.fields.len() + 2))?;
        map.serialize_entry("_uid", &uid_text(&self.uid))?;
        map.serialize_entry("_type", &self.block_type)?;
        for (key, value) in self.fields.iter() {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// One item of a list: JSON `{ "_uid", …fields }`.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemProps {
    pub uid: Uuid,
    pub fields: PropMap,
}

impl Serialize for ItemProps {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.fields.len() + 1))?;
        map.serialize_entry("_uid", &uid_text(&self.uid))?;
        for (key, value) in self.fields.iter() {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

fn uid_text(uid: &Uuid) -> String {
    uid.hyphenated().to_string()
}

/// What a page's head is derived from: its title, description, canonical URL, robots rule and
/// sharing image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeoProps {
    pub title: String,
    pub description: Option<String>,
    pub canonical: Option<String>,
    pub robots: Option<String>,
    pub og_image: Option<OgImage>,
}

/// The sharing image of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OgImage {
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub alt: String,
}

/// What a page in preview learns: the previewed leaf, the admin's origin and what to merge.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewInfo {
    /// The leaf of the preview token.
    pub leaf_id: LeafId,
    pub site: String,
    pub mode: PreviewMode,
    /// The origin of the admin.
    pub admin_origin: String,
    /// The plan of the token leaf's content type in client-merge mode; `None` in autosave-reload.
    pub plan: Option<PropsPlan>,
    pub og_image_transform: Option<String>,
    /// The page must not announce that it is ready.
    pub suppress_ready: bool,
}

impl Serialize for PreviewInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let members = if self.suppress_ready { 7 } else { 6 };
        let mut info = serializer.serialize_struct("PreviewInfo", members)?;
        info.serialize_field("leaf_id", &self.leaf_id)?;
        info.serialize_field("site", &self.site)?;
        info.serialize_field("mode", &self.mode)?;
        info.serialize_field("admin_origin", &self.admin_origin)?;
        info.serialize_field("plan", &self.plan)?;
        info.serialize_field("og_image_transform", &self.og_image_transform)?;
        if self.suppress_ready {
            info.serialize_field("suppress_ready", &true)?;
        }
        info.end()
    }
}

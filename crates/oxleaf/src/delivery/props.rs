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
use super::routes::RouteProps;
use crate::id::{AssetId, LeafId};

/// An asset as leaf props carry it: the JSON form of `oxleaf::asset::ResolvedAsset`.
pub type AssetRef = crate::asset::ResolvedAsset;

/// One transform of an image as leaf props carry it: the JSON form of
/// `oxleaf::asset::ResolvedTransform`.
pub type TransformRef = crate::asset::ResolvedTransform;

/// The props of one page: what a renderer turns into a response.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LeafProps {
    /// What the page knows about its own leaf.
    pub leaf: LeafMeta,
    /// The leaf's field values, in schema declaration order.
    pub fields: PropMap,
    /// The site of the request.
    pub site: SiteProps,
    /// One entry per site of the leaf's group, in group order, on which the leaf answers its
    /// path; empty for a non-routable leaf.
    pub alternates: Vec<Alternate>,
    /// The leaf's ancestors from the root down that resolve on the site, without fields.
    pub ancestors: Vec<LeafRef>,
    /// What the page's head is derived from.
    pub seo: SeoProps,
    /// One entry per registered layout leaf; `None` where no leaf answers.
    pub layout: BTreeMap<String, Option<LeafData>>,
    /// What the props extensions returned, merged in registration order.
    pub data: Map<String, Value>,
    /// `None` outside preview.
    pub preview: Option<PreviewInfo>,
    /// The route that answers the request; left out of the JSON form for the page's own URL
    /// (2.9).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteProps>,
    /// The page to render instead of the route's or the content type's; not part of the JSON
    /// form.
    #[serde(skip)]
    pub page: Option<String>,
}

/// What a page knows about its own leaf.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LeafMeta {
    /// The identifier of the leaf.
    pub id: LeafId,
    /// The content type handle.
    pub content_type: String,
    /// The title of the variant that is rendered; `""` when empty.
    pub title: String,
    /// The leaf's slug on the site; `""` when it has none.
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
    /// The links to the leaf's routes without captures on the site, by route name; left out of
    /// the JSON form when there are none (2.9).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub routes: BTreeMap<String, String>,
    /// Site-specific route patterns with captures, keyed by route name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub route_patterns: BTreeMap<String, String>,
}

/// One leaf's data without the page members: a layout leaf.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LeafData {
    /// What the leaf's page would know about the leaf.
    pub leaf: LeafMeta,
    /// The leaf's field values, in schema declaration order.
    pub fields: PropMap,
}

/// The site of the request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SiteProps {
    /// The handle of the site.
    pub handle: String,
    /// The declared name of the site, or its humanized handle.
    pub name: String,
    /// The locale of the site in its canonical form (`en-GB`).
    pub locale: String,
    /// The site group's handle.
    pub group: String,
    /// The absolute URL of the site's root: origin, prefix and `/`.
    pub url: String,
}

/// One site of the leaf's group on which the leaf answers its path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Alternate {
    /// The handle of the site.
    pub site: String,
    /// The declared name of the site, or its humanized handle.
    pub name: String,
    /// The locale of the site in its canonical form (`en-GB`).
    pub locale: String,
    /// The absolute URL of the leaf on that site.
    pub url: String,
    /// The site of the request.
    pub current: bool,
}

/// The props of the not-found page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NotFoundProps {
    /// The site of the request.
    pub site: SiteProps,
    /// One entry per registered layout leaf; `None` where no leaf answers.
    pub layout: BTreeMap<String, Option<LeafData>>,
}

/// A resolved leaf reference. `fields` holds the target's fields at the first level of
/// resolution and is `None` at the second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeafRef {
    /// The identifier of the target leaf.
    pub id: LeafId,
    /// The content type handle of the target leaf.
    pub content_type: String,
    /// The title of the target leaf on the site; `""` when empty.
    pub title: String,
    /// `None` for a non-routable leaf.
    pub href: Option<String>,
    /// The target's fields at the first level of resolution; `None` at the second.
    pub fields: Option<PropMap>,
}

/// A resolved link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LinkValue {
    /// A link to a routable leaf that resolves on the site.
    Page {
        /// The resolved leaf URL including any query or fragment from the link.
        href: String,
        /// The link text; `None` when empty.
        text: Option<String>,
        /// Whether the link opens in a new tab.
        new_tab: bool,
        /// The leaf the link points at.
        leaf: LinkedLeaf,
    },
    /// A link to the original file of an asset.
    Asset {
        /// The public URL of the file.
        href: String,
        /// The link text; `None` when empty.
        text: Option<String>,
        /// Whether the link opens in a new tab.
        new_tab: bool,
        /// File information for a download label.
        asset: LinkedAsset,
    },
    /// A link to a web URL or a fragment of the current page.
    Url {
        /// The sanitized URL.
        href: String,
        /// The link text; `None` when empty.
        text: Option<String>,
        /// Whether the link opens in a new tab.
        new_tab: bool,
    },
    /// `href` is `mailto:` and the address.
    Email {
        /// `mailto:` followed by the address.
        href: String,
        /// The link text; `None` when empty.
        text: Option<String>,
        /// Always `false` for an email link.
        new_tab: bool,
        /// The email address.
        email: String,
    },
    /// `href` is `tel:` and the digits, with a leading `+` kept.
    Phone {
        /// `tel:` followed by the digits, with a leading `+` kept.
        href: String,
        /// The link text; `None` when empty.
        text: Option<String>,
        /// Always `false` for a phone link.
        new_tab: bool,
        /// The phone number as it is stored.
        phone: String,
    },
}

/// The leaf a link of type `page` points at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkedLeaf {
    /// The identifier of the leaf.
    pub id: LeafId,
    /// The content type handle of the leaf.
    pub content_type: String,
    /// The title of the leaf on the site; `""` when empty.
    pub title: String,
}

/// File information for a link to the original asset, without image transforms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkedAsset {
    /// The identifier of the asset.
    pub id: AssetId,
    /// The normalized filename including its extension.
    pub filename: String,
    /// The media type of the original file.
    pub media_type: String,
    /// Bytes in the original file.
    pub size: u64,
    /// The asset's title on the current site.
    pub title: String,
}

impl From<&AssetRef> for LinkedAsset {
    fn from(asset: &AssetRef) -> Self {
        Self {
            id: asset.id,
            filename: asset.filename.clone(),
            media_type: asset.media_type.clone(),
            size: asset.size,
            title: asset.title.clone(),
        }
    }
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
    /// A link field; `None` when it is empty or does not resolve on the site.
    Link(Option<LinkValue>),
    /// An embed field; `None` when it is empty. Boxed: it is far larger than the other values.
    Embed(Option<Box<EmbedProps>>),
    /// A rich text field, resolved for the site; `None` when it holds no document.
    RichText(Option<RichText>),
    /// A blocks field: its blocks in order, without those of a block type it does not allow.
    Blocks(Vec<BlockProps>),
    /// A struct field: the values of its field group.
    Struct(PropMap),
    /// A list field: its items in order.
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
            PropValue::Embed(embed) => embed.serialize(serializer),
            PropValue::RichText(doc) => doc.serialize(serializer),
            PropValue::Blocks(blocks) => blocks.serialize(serializer),
            PropValue::Struct(fields) => fields.serialize(serializer),
            PropValue::List(items) => items.serialize(serializer),
        }
    }
}

/// An embed as props carry it: the stored value with its poster resolved for the site, without
/// the time its metadata was fetched and where its poster came from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EmbedProps {
    /// The provider's handle: `youtube` or `vimeo`.
    pub provider: String,
    /// The video's identifier at the provider.
    pub id: String,
    /// The canonical URL of the video.
    pub url: String,
    /// The start time in seconds.
    pub start: Option<u32>,
    /// Vimeo's hash of an unlisted video.
    pub hash: Option<String>,
    /// The title: the player's accessible name.
    pub title: String,
    /// The caption; `None` for none.
    pub caption: Option<String>,
    /// The aspect ratio as `width/height`.
    pub aspect_ratio: String,
    /// The length in seconds, when known.
    pub duration: Option<u32>,
    /// The poster image; `None` without one or when it does not resolve.
    pub poster: Option<AssetRef>,
    /// `ok`, `pending` or `unavailable`.
    pub status: String,
}

/// One block: JSON `{ "_uid", "_type", …fields }`.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockProps {
    /// The block's unique identifier: JSON `_uid`, a hyphenated UUID.
    pub uid: Uuid,
    /// The handle of the block type: JSON `_type`.
    pub block_type: String,
    /// The block's field values, in declaration order, after `_uid` and `_type`.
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
    /// The item's unique identifier: JSON `_uid`, a hyphenated UUID.
    pub uid: Uuid,
    /// The item's field values, in declaration order, after `_uid`.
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
    /// The page title: the meta title when it is not empty, else the leaf's title.
    pub title: String,
    /// The meta description; `None` when it is empty.
    pub description: Option<String>,
    /// The canonical URL: the leaf's absolute URL; `None` for a non-routable leaf.
    pub canonical: Option<String>,
    /// `"noindex"` outside production, in preview or on a page hidden from search engines.
    pub robots: Option<String>,
    /// The sharing image; `None` without an image asset in the `Seo` field.
    pub og_image: Option<OgImage>,
}

/// The sharing image of a page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OgImage {
    /// The absolute URL of the image: the sharing transform's file when the asset has it, else
    /// the original.
    pub url: String,
    /// The width of the image in pixels; `None` when unknown.
    pub width: Option<u32>,
    /// The height of the image in pixels; `None` when unknown.
    pub height: Option<u32>,
    /// The alt text of the asset on the site; `""` when empty.
    pub alt: String,
}

/// What a page in preview learns: the previewed leaf, the admin's origin and what to merge.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewInfo {
    /// The leaf of the preview token.
    pub leaf_id: LeafId,
    /// The handle of the site the page is previewed on.
    pub site: String,
    /// How the admin previews the renderer's pages.
    pub mode: PreviewMode,
    /// The origin of the admin.
    pub admin_origin: String,
    /// The plan of the token leaf's content type in client-merge mode; `None` in autosave-reload.
    pub plan: Option<PropsPlan>,
    /// The handle of the transform the sharing image uses; `None` when the app registered none.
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

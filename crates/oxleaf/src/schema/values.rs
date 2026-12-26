//! The value types a site uses in its structs and the field type of every Rust type of that table:
//! its declaration side (field kind, options, empty value, default) and the typed read and the
//! write of the stored shapes.
//!
//! The typed read (`__read`) is the typed value of the read form: it decides what is readable with
//! the functions of `crate::schema::document::read`, the same ones `SchemaDescription::read` uses,
//! and an unreadable value leaves the field to its default. So `T::from_fields(stored)` is the
//! typed value of `read(stored)` and never fails.

use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde_json::Value;
use uuid::Uuid;

use super::builder::SchemaBuilder;
use super::description::{FieldKind, FieldType, LinkType, Precision};
use super::document::read;
use super::field_value::{FieldAttrs, FieldDescription, FieldValue, NoDefault, SealedFieldValue};
use super::rich_text::{self, RichTextProfile};
use super::{BlockSet, ContentType, FieldGroup, Fields, Options};
use crate::id::{AssetId, LeafId, parse_uuid};

/// The identifier of a block or a list item: its `_uid`, a version-4 UUID.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uid(Uuid);

impl Uid {
    /// The identifier with this UUID.
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Uid {
        Uid(uuid)
    }

    /// The identifier's UUID.
    #[must_use]
    pub const fn as_uuid(&self) -> Uuid {
        self.0
    }

    /// The identifier in a text of 36 characters with hyphens, in any letter case.
    #[must_use]
    pub fn parse(text: &str) -> Option<Uid> {
        parse_uuid(text).map(Uid)
    }
}

impl From<Uuid> for Uid {
    fn from(uuid: Uuid) -> Uid {
        Uid(uuid)
    }
}

/// 36 lowercase characters with hyphens.
impl fmt::Display for Uid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.hyphenated(), f)
    }
}

impl fmt::Debug for Uid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Uid({})", self.0.hyphenated())
    }
}

/// A block or a list item with its `_uid`.
#[derive(Clone, PartialEq, Debug)]
pub struct Item<T> {
    /// The block's or item's `_uid`.
    pub uid: Uid,
    /// The typed value of the block or item.
    pub value: T,
}

/// The value of a blocks field: its blocks in editor order.
pub struct Blocks<E: BlockSet>(Vec<Item<E>>);

/// The value of a list of structs: its items in editor order.
pub struct List<G: FieldGroup>(Vec<Item<G>>);

macro_rules! item_collection {
    ($name:ident, $bound:ident) => {
        impl<T: $bound> $name<T> {
            /// No items.
            #[must_use]
            pub fn new() -> Self {
                $name(Vec::new())
            }

            /// The items.
            #[must_use]
            pub fn into_vec(self) -> Vec<Item<T>> {
                self.0
            }
        }

        impl<T: $bound> Default for $name<T> {
            fn default() -> Self {
                $name::new()
            }
        }

        impl<T: $bound> Deref for $name<T> {
            type Target = [Item<T>];

            fn deref(&self) -> &[Item<T>] {
                &self.0
            }
        }

        impl<T: $bound> IntoIterator for $name<T> {
            type Item = Item<T>;
            type IntoIter = std::vec::IntoIter<Item<T>>;

            fn into_iter(self) -> Self::IntoIter {
                self.0.into_iter()
            }
        }

        impl<'a, T: $bound> IntoIterator for &'a $name<T> {
            type Item = &'a Item<T>;
            type IntoIter = std::slice::Iter<'a, Item<T>>;

            fn into_iter(self) -> Self::IntoIter {
                self.0.iter()
            }
        }

        impl<T: $bound> FromIterator<Item<T>> for $name<T> {
            fn from_iter<I: IntoIterator<Item = Item<T>>>(items: I) -> Self {
                $name(items.into_iter().collect())
            }
        }

        impl<T: $bound + Clone> Clone for $name<T> {
            fn clone(&self) -> Self {
                $name(self.0.clone())
            }
        }

        impl<T: $bound + PartialEq> PartialEq for $name<T> {
            fn eq(&self, other: &Self) -> bool {
                self.0 == other.0
            }
        }

        impl<T: $bound + fmt::Debug> fmt::Debug for $name<T> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_list().entries(&self.0).finish()
            }
        }
    };
}

item_collection!(Blocks, BlockSet);
item_collection!(List, FieldGroup);

/// What a relation may point at: [`AnyLeaf`] or a content type.
pub trait RelTarget: Send + Sync + 'static {
    /// The handle of the one allowed content type; `None` for [`AnyLeaf`], whose field names its
    /// targets with `#[field(to(A, B))]`.
    #[doc(hidden)]
    const TARGET: Option<&'static str>;
}

/// The target of a relation to several content types: `Rel` without a type parameter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AnyLeaf;

impl RelTarget for AnyLeaf {
    const TARGET: Option<&'static str> = None;
}

impl<T: ContentType> RelTarget for T {
    const TARGET: Option<&'static str> = Some(T::HANDLE);
}

/// A reference to a leaf. `T` names the one allowed content type; `Rel` alone (`Rel<AnyLeaf>`)
/// allows the content types of the field's `to(...)`.
pub struct Rel<T: RelTarget = AnyLeaf>(LeafId, PhantomData<fn() -> T>);

impl<T: RelTarget> Rel<T> {
    /// A reference to the leaf with this identifier.
    #[must_use]
    pub const fn new(id: LeafId) -> Self {
        Rel(id, PhantomData)
    }

    /// The leaf's identifier.
    #[must_use]
    pub const fn id(&self) -> LeafId {
        self.0
    }
}

impl<T: RelTarget> Clone for Rel<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: RelTarget> Copy for Rel<T> {}

impl<T: RelTarget> PartialEq for Rel<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: RelTarget> Eq for Rel<T> {}

impl<T: RelTarget> std::hash::Hash for Rel<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl<T: RelTarget> fmt::Debug for Rel<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Rel({})", self.0)
    }
}

/// An email address that follows the email rule.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Email(String);

impl Email {
    /// The address as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The text is not a valid email address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InvalidEmail;

impl fmt::Display for InvalidEmail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a valid email address")
    }
}

impl std::error::Error for InvalidEmail {}

impl TryFrom<String> for Email {
    type Error = InvalidEmail;

    /// Removes leading and trailing tabs, line breaks and spaces, then checks the length (at most
    /// 254 characters) and the pattern of the HTML standard for `input type="email"`.
    fn try_from(text: String) -> Result<Email, InvalidEmail> {
        let trimmed = read::trim_blank(&text);
        if trimmed.chars().count() <= 254 && is_email(trimmed) {
            Ok(Email(trimmed.to_owned()))
        } else {
            Err(InvalidEmail)
        }
    }
}

impl TryFrom<&str> for Email {
    type Error = InvalidEmail;

    fn try_from(text: &str) -> Result<Email, InvalidEmail> {
        Email::try_from(text.to_owned())
    }
}

/// The email grammar: `local "@" label *( "." label )`.
fn is_email(text: &str) -> bool {
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c));
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    local_ok && domain.split('.').all(label_ok)
}

/// A rich text value: one document in the Tiptap/ProseMirror format. A typed read holds the stored
/// value sanitized for the field's profile.
#[derive(Clone, PartialEq, Debug)]
pub struct RichText(Value);

impl RichText {
    /// The empty document: `{ "type": "doc", "content": [ { "type": "paragraph" } ] }`.
    #[must_use]
    pub fn empty() -> RichText {
        RichText(empty_document())
    }

    /// The document as JSON.
    #[must_use]
    pub fn as_value(&self) -> &Value {
        &self.0
    }

    /// The texts of its text nodes in document order, with `\n` for every hard break and between
    /// the texts of two text blocks: [`rich_text_plain`](super::rich_text_plain).
    #[must_use]
    pub fn plain_text(&self) -> String {
        rich_text::rich_text_plain(&self.0)
    }

    /// True when it has no text node with a character other than a tab, a line break or a space,
    /// and no image.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !rich_text::has_content(&self.0)
    }
}

fn empty_document() -> Value {
    serde_json::json!({ "type": "doc", "content": [ { "type": "paragraph" } ] })
}

/// The rich text profile of a field declared with `attrs`.
fn profile(attrs: &FieldAttrs<'_>) -> RichTextProfile {
    RichTextProfile::from_features(attrs.allow, attrs.deny, attrs.headings, attrs.link_types)
}

/// The value of a link field.
///
/// Use [`Link::Page`] for internal pages. A suffix such as `#team` or `?view=list#team` follows
/// the page when it moves. [`Link::Asset`] points to the original file and counts as a usage of
/// that asset. [`Link::Url`] accepts HTTP and HTTPS URLs or a same-page anchor such as `#top`.
/// A field can restrict the choices with `#[field(link_types(page, url, asset))]`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Link {
    /// A link to a leaf; stored with `"type": "page"`.
    Page {
        /// The leaf the link points at.
        leaf: LeafId,
        /// A query or fragment appended after resolving the leaf on the current site.
        suffix: Option<String>,
        /// Whether the link opens in a new tab.
        new_tab: bool,
        /// The link's text; `None` for none. An empty text is stored as `null`.
        text: Option<String>,
    },
    /// A link to the original file of an asset.
    Asset {
        /// The asset the link points at.
        asset: AssetId,
        /// Whether the link opens in a new tab.
        new_tab: bool,
        /// The link's text; `None` for none. An empty text is stored as `null`.
        text: Option<String>,
    },
    /// A web URL or same-page anchor, stored with `"type": "url"`.
    Url {
        /// The URL.
        url: String,
        /// Whether the link opens in a new tab.
        new_tab: bool,
        /// The link's text; `None` for none. An empty text is stored as `null`.
        text: Option<String>,
    },
    /// A link to an email address; stored with `"type": "email"`.
    Email {
        /// The email address.
        email: String,
        /// The link's text; `None` for none. An empty text is stored as `null`.
        text: Option<String>,
    },
    /// A link to a phone number; stored with `"type": "phone"`.
    Phone {
        /// The phone number.
        phone: String,
        /// The link's text; `None` for none. An empty text is stored as `null`.
        text: Option<String>,
    },
}

impl Link {
    /// The stored object: only the members of its type, `text` always present.
    pub(crate) fn write(&self) -> Value {
        let text = |text: &Option<String>| {
            text.as_deref()
                .filter(|text| !text.is_empty())
                .map_or(Value::Null, Value::from)
        };
        match self {
            Link::Page {
                leaf,
                suffix,
                new_tab,
                text: t,
            } => {
                // Preserve the stored shape of existing page links and rich text marks.
                let mut value = serde_json::json!({ "type": "page", "leaf": leaf.to_string() });
                if let Some(suffix) = suffix.as_deref().filter(|s| !s.is_empty()) {
                    value["suffix"] = Value::from(suffix);
                }
                if *new_tab {
                    value["new_tab"] = Value::Bool(true);
                }
                value["text"] = text(t);
                value
            }
            Link::Asset {
                asset,
                new_tab,
                text: t,
            } => serde_json::json!({
                "type": "asset", "asset": asset.to_string(), "new_tab": new_tab, "text": text(t),
            }),
            Link::Url {
                url,
                new_tab,
                text: t,
            } => serde_json::json!({
                "type": "url", "url": url, "new_tab": new_tab, "text": text(t),
            }),
            Link::Email { email, text: t } => serde_json::json!({
                "type": "email", "email": email, "text": text(t),
            }),
            Link::Phone { phone, text: t } => serde_json::json!({
                "type": "phone", "phone": phone, "text": text(t),
            }),
        }
    }
}

/// The value of an embed field: a video at a provider (YouTube, Vimeo), with its title, poster
/// and metadata. Its provider, identifier, hash, start and canonical URL come from the URL the
/// editor gave; the title and caption are the editor's; the aspect ratio, duration and provider
/// poster are filled when the metadata is fetched. Renderers build the player's URL from the
/// provider and identifier; the value never holds provider HTML.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize, schemars::JsonSchema)]
pub struct Embed {
    /// The provider's handle: `youtube` or `vimeo`.
    pub provider: String,
    /// The video's identifier at the provider.
    pub id: String,
    /// The canonical URL of the video.
    pub url: String,
    /// The start time in seconds; `None` from the beginning.
    pub start: Option<u32>,
    /// Vimeo's hash of an unlisted video.
    pub hash: Option<String>,
    /// The title: the player's accessible name and its play button's label.
    pub title: String,
    /// A caption below the player; `None` for none.
    pub caption: Option<String>,
    /// The aspect ratio as `width/height`, `16/9` until the metadata says otherwise.
    pub aspect_ratio: String,
    /// The length in seconds, when the metadata gave it.
    pub duration: Option<u32>,
    /// The poster image in the asset library.
    pub poster: Option<Poster>,
    /// Whether the metadata is fetched.
    pub status: EmbedStatus,
    /// When the metadata was fetched.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub fetched_at: Option<laravel::time::Timestamp>,
}

/// The poster of an embed: an image asset and where it came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, schemars::JsonSchema)]
pub struct Poster {
    /// The image in the asset library.
    pub asset: AssetId,
    /// Who chose it: the provider's thumbnail, or the editor.
    pub source: PosterSource,
}

/// Where an embed's poster came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PosterSource {
    /// The provider's thumbnail, copied into the library; a refresh may replace it.
    Provider,
    /// The editor's own choice; a refresh never replaces it.
    Custom,
}

impl PosterSource {
    /// The wire form: `provider` or `custom`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            PosterSource::Provider => "provider",
            PosterSource::Custom => "custom",
        }
    }
}

/// Whether an embed's metadata is fetched.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EmbedStatus {
    /// Fetched.
    Ok,
    /// Not fetched yet.
    Pending,
    /// The provider says the video does not exist or is private.
    Unavailable,
}

impl EmbedStatus {
    /// The wire form: `ok`, `pending` or `unavailable`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            EmbedStatus::Ok => "ok",
            EmbedStatus::Pending => "pending",
            EmbedStatus::Unavailable => "unavailable",
        }
    }

    /// The status of a wire form.
    #[must_use]
    pub fn from_wire(wire: &str) -> Option<EmbedStatus> {
        [
            EmbedStatus::Ok,
            EmbedStatus::Pending,
            EmbedStatus::Unavailable,
        ]
        .into_iter()
        .find(|status| status.wire() == wire)
    }
}

impl Embed {
    /// The stored object: every member, in this order, `null` where a value is absent.
    pub(crate) fn write(&self) -> Value {
        serde_json::json!({
            "provider": self.provider,
            "id": self.id,
            "url": self.url,
            "start": self.start,
            "hash": self.hash,
            "title": self.title,
            "caption": self.caption,
            "aspect_ratio": self.aspect_ratio,
            "duration": self.duration,
            "poster": self.poster.map(|poster| serde_json::json!({
                "asset": poster.asset.to_string(),
                "source": poster.source.wire(),
            })),
            "status": self.status.wire(),
            "fetched_at": self.fetched_at.map(crate::time::wire),
        })
    }
}

/// A field kind with its empty stored value.
fn described(kind: FieldKind, empty: Value) -> FieldDescription {
    FieldDescription { kind, empty }
}

/// A count option (`min`, `max` of a collection) from an attribute value.
fn count(value: Option<f64>) -> Option<u32> {
    value.and_then(|value| {
        // A whole number in the range of u32 converts without loss.
        (value >= 0.0 && value.fract() == 0.0 && value <= f64::from(u32::MAX))
            .then_some(value as u32)
    })
}

#[diagnostic::do_not_recommend]
impl FieldValue for String {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for String {
    const TYPE: FieldType = FieldType::Text;
    type DefaultArg = str;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(
            FieldKind::Text {
                multiline: attrs.multiline,
                monospace: attrs.monospace,
                max: count(attrs.max),
            },
            Value::from(""),
        )
    }

    fn __default(value: &str) -> Value {
        Value::from(value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::text(value).map(str::to_owned)
    }

    fn __zero() -> Self {
        String::new()
    }

    fn __write(&self) -> Value {
        Value::from(self.as_str())
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for RichText {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for RichText {
    const TYPE: FieldType = FieldType::RichText;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(FieldKind::RichText(profile(attrs)), empty_document())
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    /// Sanitized for the default profile: a rich text field always has a profile, which
    /// [`__read_field`](SealedFieldValue::__read_field) reads from its attributes.
    fn __read(value: &Value) -> Option<Self> {
        Self::__read_field(value, &FieldAttrs::DEFAULT)
    }

    /// The read form: the stored value sanitized for the field's profile, with the mark order of
    /// the catalogue every description built from Rust types carries. Every value is readable.
    fn __read_field(value: &Value, attrs: &FieldAttrs<'_>) -> Option<Self> {
        Some(RichText(read::rich_text(
            value,
            &profile(attrs),
            &rich_text::MARK_ORDER,
        )))
    }

    fn __zero() -> Self {
        RichText::empty()
    }

    fn __write(&self) -> Value {
        self.0.clone()
    }
}

fn number_kind(integer: bool, nullable: bool, attrs: &FieldAttrs<'_>) -> FieldKind {
    FieldKind::Number {
        integer,
        min: attrs.min,
        max: attrs.max,
        nullable,
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for i64 {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for i64 {
    const TYPE: FieldType = FieldType::Number;
    type DefaultArg = i64;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(number_kind(true, false, attrs), Value::from(0))
    }

    fn __default(value: &i64) -> Value {
        Value::from(*value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::integer(value)
    }

    fn __zero() -> Self {
        0
    }

    fn __write(&self) -> Value {
        Value::from(*self)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<i64> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<i64> {
    const TYPE: FieldType = FieldType::Number;
    const NULLABLE: bool = true;
    type DefaultArg = i64;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(number_kind(true, true, attrs), Value::Null)
    }

    fn __default(value: &i64) -> Value {
        Value::from(*value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, read::integer)
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.map_or(Value::Null, Value::from)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for f64 {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for f64 {
    const TYPE: FieldType = FieldType::Number;
    const DECIMAL: bool = true;
    type DefaultArg = f64;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(number_kind(false, false, attrs), Value::from(0.0))
    }

    fn __default(value: &f64) -> Value {
        Value::from(*value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::decimal(value)
    }

    fn __zero() -> Self {
        0.0
    }

    fn __write(&self) -> Value {
        Value::from(*self)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<f64> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<f64> {
    const TYPE: FieldType = FieldType::Number;
    const NULLABLE: bool = true;
    const DECIMAL: bool = true;
    type DefaultArg = f64;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(number_kind(false, true, attrs), Value::Null)
    }

    fn __default(value: &f64) -> Value {
        Value::from(*value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, read::decimal)
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.map_or(Value::Null, Value::from)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for bool {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for bool {
    const TYPE: FieldType = FieldType::Boolean;
    type DefaultArg = bool;

    fn __describe(_: &mut SchemaBuilder, _: &FieldAttrs<'_>) -> FieldDescription {
        described(FieldKind::Boolean, Value::Bool(false))
    }

    fn __default(value: &bool) -> Value {
        Value::Bool(*value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::boolean(value)
    }

    fn __zero() -> Self {
        false
    }

    fn __write(&self) -> Value {
        Value::Bool(*self)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<Timestamp> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<Timestamp> {
    const TYPE: FieldType = FieldType::DateTime;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, _: &FieldAttrs<'_>) -> FieldDescription {
        described(
            FieldKind::DateTime {
                precision: Precision::DateTime,
            },
            Value::Null,
        )
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, read::date_time)
    }

    fn __zero() -> Self {
        None
    }

    /// `YYYY-MM-DDTHH:MM:SSZ`: UTC with whole seconds.
    fn __write(&self) -> Value {
        self.map_or(Value::Null, |time| {
            Value::from(read::format_date_time(&time))
        })
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<Date> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<Date> {
    const TYPE: FieldType = FieldType::DateTime;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, _: &FieldAttrs<'_>) -> FieldDescription {
        described(
            FieldKind::DateTime {
                precision: Precision::Date,
            },
            Value::Null,
        )
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, read::date)
    }

    fn __zero() -> Self {
        None
    }

    /// `YYYY-MM-DD`.
    fn __write(&self) -> Value {
        self.map_or(Value::Null, |date| Value::from(read::format_date(&date)))
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<Email> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<Email> {
    const TYPE: FieldType = FieldType::Email;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, _: &FieldAttrs<'_>) -> FieldDescription {
        described(FieldKind::Email, Value::Null)
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, |value| {
            read::text(value).map(|text| Email(text.to_owned()))
        })
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.as_ref()
            .map_or(Value::Null, |email| Value::from(email.as_str()))
    }
}

/// The value of an option, as a stored value.
fn option_value<E: Options>(option: &E) -> Value {
    Value::from(option.value())
}

/// The option of a stored value: a string equal to one of the option values.
fn read_option<E: Options>(value: &Value) -> Option<E> {
    read::option(value, E::from_value)
}

#[diagnostic::do_not_recommend]
impl<E: Options> FieldValue for Option<E> {}
#[diagnostic::do_not_recommend]
impl<E: Options> SealedFieldValue for Option<E> {
    const TYPE: FieldType = FieldType::Select;
    const NULLABLE: bool = true;
    type DefaultArg = E;

    fn __describe(_: &mut SchemaBuilder, _: &FieldAttrs<'_>) -> FieldDescription {
        described(
            FieldKind::Select {
                options: E::options(),
                nullable: true,
            },
            Value::Null,
        )
    }

    fn __default(value: &E) -> Value {
        option_value(value)
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, read_option)
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.as_ref().map_or(Value::Null, option_value)
    }
}

/// The values of a multi-select field in the stored shape: without duplicates, in the order the
/// options are declared.
fn option_values<E: Options>(options: &[E]) -> Value {
    let values: Vec<&str> = options.iter().map(Options::value).collect();
    Value::Array(
        E::options()
            .into_iter()
            .filter(|option| values.contains(&option.value.as_str()))
            .map(|option| Value::from(option.value))
            .collect(),
    )
}

#[diagnostic::do_not_recommend]
impl<E: Options> FieldValue for Vec<E> {}
#[diagnostic::do_not_recommend]
impl<E: Options> SealedFieldValue for Vec<E> {
    const TYPE: FieldType = FieldType::MultiSelect;
    type DefaultArg = [E];

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(
            FieldKind::MultiSelect {
                options: E::options(),
                min: count(attrs.min),
                max: count(attrs.max),
            },
            Value::Array(Vec::new()),
        )
    }

    fn __default(value: &[E]) -> Value {
        option_values(value)
    }

    /// Without duplicates, in declaration order.
    fn __read(value: &Value) -> Option<Self> {
        let options = E::options();
        read::chosen(value, &options).map(|chosen| {
            chosen
                .into_iter()
                .filter_map(|index| options.get(index))
                .filter_map(|option| E::from_value(&option.value))
                .collect()
        })
    }

    fn __zero() -> Self {
        Vec::new()
    }

    fn __write(&self) -> Value {
        option_values(self)
    }
}

fn relation_kind<T: RelTarget>(multiple: bool, attrs: &FieldAttrs<'_>) -> FieldKind {
    let to = match T::TARGET {
        Some(handle) => vec![handle.to_owned()],
        None => attrs.to.iter().map(|handle| (*handle).to_owned()).collect(),
    };
    FieldKind::Relation {
        to,
        multiple,
        min: count(attrs.min),
        max: count(attrs.max),
        full: attrs.full,
    }
}

#[diagnostic::do_not_recommend]
impl<T: RelTarget> FieldValue for Option<Rel<T>> {}
#[diagnostic::do_not_recommend]
impl<T: RelTarget> SealedFieldValue for Option<Rel<T>> {
    const TYPE: FieldType = FieldType::Relation;
    const TYPED_RELATION: bool = T::TARGET.is_some();
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(relation_kind::<T>(false, attrs), Value::Null)
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, |value| {
            read::identifier(value)
                .and_then(|id| LeafId::from_uuid(id).ok())
                .map(Rel::new)
        })
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.map_or(Value::Null, |rel| Value::from(rel.id().to_string()))
    }
}

#[diagnostic::do_not_recommend]
impl<T: RelTarget> FieldValue for Vec<Rel<T>> {}
#[diagnostic::do_not_recommend]
impl<T: RelTarget> SealedFieldValue for Vec<Rel<T>> {
    const TYPE: FieldType = FieldType::Relation;
    const MULTIPLE: bool = true;
    const TYPED_RELATION: bool = T::TARGET.is_some();
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(relation_kind::<T>(true, attrs), Value::Array(Vec::new()))
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::identifiers(value).map(|ids| {
            ids.into_iter()
                .filter_map(|id| LeafId::from_uuid(id).ok())
                .map(Rel::new)
                .collect()
        })
    }

    fn __zero() -> Self {
        Vec::new()
    }

    fn __write(&self) -> Value {
        Value::Array(
            self.iter()
                .map(|rel| Value::from(rel.id().to_string()))
                .collect(),
        )
    }
}

fn asset_kind(multiple: bool, attrs: &FieldAttrs<'_>) -> FieldKind {
    FieldKind::Asset {
        accept: attrs.accept.to_vec(),
        multiple,
        min: count(attrs.min),
        max: count(attrs.max),
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<AssetId> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<AssetId> {
    const TYPE: FieldType = FieldType::Asset;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(asset_kind(false, attrs), Value::Null)
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::nullable(value, |value| {
            read::identifier(value).and_then(|id| AssetId::from_uuid(id).ok())
        })
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.map_or(Value::Null, |id| Value::from(id.to_string()))
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Vec<AssetId> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Vec<AssetId> {
    const TYPE: FieldType = FieldType::Asset;
    const MULTIPLE: bool = true;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(asset_kind(true, attrs), Value::Array(Vec::new()))
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::identifiers(value).map(|ids| {
            ids.into_iter()
                .filter_map(|id| AssetId::from_uuid(id).ok())
                .collect()
        })
    }

    fn __zero() -> Self {
        Vec::new()
    }

    fn __write(&self) -> Value {
        Value::Array(self.iter().map(|id| Value::from(id.to_string())).collect())
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<Link> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<Link> {
    const TYPE: FieldType = FieldType::Link;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        described(
            FieldKind::Link {
                link_types: attrs
                    .link_types
                    .map_or_else(|| LinkType::ALL.to_vec(), <[LinkType]>::to_vec),
            },
            Value::Null,
        )
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::link(value)
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.as_ref().map_or(Value::Null, Link::write)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<Embed> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<Embed> {
    const TYPE: FieldType = FieldType::Embed;
    type DefaultArg = NoDefault;

    fn __describe(_: &mut SchemaBuilder, _: &FieldAttrs<'_>) -> FieldDescription {
        described(FieldKind::Embed, Value::Null)
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        read::embed(value)
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.as_ref().map_or(Value::Null, Embed::write)
    }
}

#[diagnostic::do_not_recommend]
impl<E: BlockSet> FieldValue for Blocks<E> {}
#[diagnostic::do_not_recommend]
impl<E: BlockSet> SealedFieldValue for Blocks<E> {
    const TYPE: FieldType = FieldType::Blocks;
    type DefaultArg = NoDefault;

    fn __describe(builder: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        let set = builder.block_set::<E>();
        described(
            FieldKind::Blocks {
                blocks: set.blocks,
                groups: set.groups,
                min: count(attrs.min),
                max: count(attrs.max),
            },
            Value::Array(Vec::new()),
        )
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        let elements = value.as_array()?;
        Some(Blocks(
            elements
                .iter()
                .filter_map(|element| {
                    let object = element.as_object()?;
                    let uid = Uid(read::item_uid(object)?);
                    let value = E::from_block(read::block_type(object)?, object)?;
                    Some(Item { uid, value })
                })
                .collect(),
        ))
    }

    fn __zero() -> Self {
        Blocks::new()
    }

    fn __write(&self) -> Value {
        Value::Array(
            self.iter()
                .map(|item| {
                    let mut object = Fields::new();
                    object.insert("_uid".to_owned(), Value::from(item.uid.to_string()));
                    object.insert("_type".to_owned(), Value::from(item.value.type_handle()));
                    object.extend(item.value.to_fields());
                    Value::Object(object)
                })
                .collect(),
        )
    }
}

#[diagnostic::do_not_recommend]
impl<G: FieldGroup + FieldValue> FieldValue for List<G> {}
#[diagnostic::do_not_recommend]
impl<G: FieldGroup + FieldValue> SealedFieldValue for List<G> {
    const TYPE: FieldType = FieldType::List;
    const ITEM_KEYED: bool = G::KEYED;
    const ITEM_CELLS: bool = G::CELLS;
    type DefaultArg = NoDefault;

    fn __describe(builder: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        let group = builder.group::<G>();
        described(
            FieldKind::List {
                group,
                min: count(attrs.min),
                max: count(attrs.max),
                table: attrs.table,
            },
            Value::Array(Vec::new()),
        )
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        let elements = value.as_array()?;
        Some(List(
            elements
                .iter()
                .filter_map(|element| {
                    let object = element.as_object()?;
                    Some(Item {
                        uid: Uid(read::item_uid(object)?),
                        value: G::from_fields(object),
                    })
                })
                .collect(),
        ))
    }

    fn __zero() -> Self {
        List::new()
    }

    fn __write(&self) -> Value {
        Value::Array(
            self.iter()
                .map(|item| {
                    let mut object = Fields::new();
                    object.insert("_uid".to_owned(), Value::from(item.uid.to_string()));
                    object.extend(item.value.to_fields());
                    Value::Object(object)
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn plain_text_joins_text_blocks_with_line_breaks() {
        let text = RichText(json!({ "type": "doc", "content": [
            { "type": "heading", "attrs": { "level": 2 }, "content": [ { "type": "text", "text": "Title" } ] },
            { "type": "paragraph", "content": [
                { "type": "text", "text": "a" }, { "type": "hardBreak" }, { "type": "text", "text": "b" }
            ] },
            { "type": "image", "attrs": { "asset": "3c0e7f6a-1b2d-4c3e-9f4a-5b6c7d8e9f01" } },
            { "type": "bulletList", "content": [
                { "type": "listItem", "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": "x" } ] } ] },
                { "type": "listItem", "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": "y" } ] } ] }
            ] },
            { "type": "paragraph" }
        ] }));

        assert_eq!(text.plain_text(), "Title\na\nb\nx\ny");
        assert!(!text.is_empty());
    }

    #[test]
    fn a_document_with_only_blank_text_is_empty() {
        let blank = RichText(json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [ { "type": "text", "text": "  " }, { "type": "hardBreak" } ] }
        ] }));
        let image = RichText(json!({ "type": "doc", "content": [
            { "type": "image", "attrs": { "asset": "3c0e7f6a-1b2d-4c3e-9f4a-5b6c7d8e9f01" } }
        ] }));

        assert!(blank.is_empty());
        assert!(RichText::empty().is_empty());
        assert!(!image.is_empty());
    }

    #[test]
    fn an_email_follows_the_rule_of_6_6() {
        assert_eq!(
            Email::try_from("  ada@oxleaf.test \n").map(|email| email.as_str().to_owned()),
            Ok("ada@oxleaf.test".to_owned())
        );
        for text in [
            "not-an-email",
            "",
            "a@-b.test",
            "a@b-.test",
            "a b@c.test",
            "a@b..test",
            "@b.test",
        ] {
            assert_eq!(Email::try_from(text), Err(InvalidEmail), "{text}");
        }
        let long = format!("{}@b.test", "a".repeat(250));
        assert_eq!(Email::try_from(long), Err(InvalidEmail));
    }

    #[test]
    fn a_link_reads_and_writes_its_stored_shape() {
        let stored =
            json!({ "type": "url", "url": "https://example.com", "new_tab": true, "text": null });
        let link = read::link(&stored).flatten().expect("a link");

        assert_eq!(
            link,
            Link::Url {
                url: "https://example.com".to_owned(),
                new_tab: true,
                text: None
            }
        );
        assert_eq!(link.write(), stored);
        assert_eq!(
            read::link(&json!({ "type": "page", "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10", "text": "Go" }))
                .flatten()
                .map(|link| link.write()),
            Some(json!({ "type": "page", "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10", "text": "Go" }))
        );
        assert_eq!(read::link(&json!({ "type": "fax", "fax": "1" })), None);
        assert_eq!(read::link(&json!({ "type": "url", "url": "" })), None);
    }

    #[test]
    fn times_are_written_in_utc_with_whole_seconds() {
        let time =
            <Option<Timestamp>>::__read(&json!("2026-12-03T10:15:30+01:00")).expect("readable");
        assert_eq!(time.__write(), json!("2026-12-03T09:15:30Z"));

        let date = <Option<Date>>::__read(&json!("2026-02-28")).expect("readable");
        assert_eq!(date.__write(), json!("2026-02-28"));
        assert_eq!(<Option<Date>>::__read(&json!("2026-02-30")), None);
    }

    #[test]
    fn an_integer_reads_only_whole_numbers_in_range() {
        assert_eq!(i64::__read(&json!(5)), Some(5));
        assert_eq!(i64::__read(&json!(5.0)), Some(5));
        assert_eq!(i64::__read(&json!(2.5)), None);
        assert_eq!(i64::__read(&json!(9_007_199_254_740_992_i64)), None);
        assert_eq!(<Option<i64>>::__read(&json!(null)), Some(None));
        assert_eq!(<Option<i64>>::__read(&json!("5")), None);
    }

    #[test]
    fn a_count_is_a_whole_non_negative_number() {
        assert_eq!(count(Some(3.0)), Some(3));
        assert_eq!(count(Some(-1.0)), None);
        assert_eq!(count(Some(1.5)), None);
        assert_eq!(count(None), None);
    }
}

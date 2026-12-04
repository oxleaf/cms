//! The value types a site uses in its structs (docs/spec/content-model.md 2.4) and the field type
//! of every Rust type of that table: its declaration side (field kind, options, empty value,
//! default) and a plain read and write of the stored shapes of section 6.
//!
//! The plain read takes a stored value that has the stored shape of its type and leaves the rest
//! to the field's default. Tolerant reads in full, `blank`, `apply`, validation and rich text
//! canonicalization belong to the document functions of section 5.

use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::builder::SchemaBuilder;
use super::description::{FieldKind, FieldType, LinkType, MAX_SAFE_INTEGER, Precision};
use super::field_value::{FieldAttrs, FieldDescription, FieldValue, NoDefault, SealedFieldValue};
use super::rich_text::RichTextProfile;
use super::{BlockSet, ContentType, FieldGroup, Fields, Options};
use crate::id::{AssetId, LeafId, parse_uuid};

/// The identifier of a block or a list item: its `_uid`, a version-4 UUID.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uid(Uuid);

impl Uid {
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Uid {
        Uid(uuid)
    }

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
    pub uid: Uid,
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

/// An email address that follows the rule of 6.6.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Email(String);

impl Email {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The text is not a valid email address (6.6).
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
        let trimmed = trim_blank(&text);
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

/// The text without leading and trailing U+0009, U+000A, U+000D and U+0020.
fn trim_blank(text: &str) -> &str {
    text.trim_matches(['\t', '\n', '\r', ' '])
}

/// The email grammar of 6.6: `local "@" label *( "." label )`.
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

/// A rich text value: one document in the Tiptap/ProseMirror format (section 7).
#[derive(Clone, PartialEq, Debug)]
pub struct RichText(Value);

impl RichText {
    /// The empty document: `{ "type": "doc", "content": [ { "type": "paragraph" } ] }`.
    #[must_use]
    pub fn empty() -> RichText {
        RichText(empty_document())
    }

    #[must_use]
    pub fn as_value(&self) -> &Value {
        &self.0
    }

    /// The texts of its text nodes in document order, with `\n` for every hard break and between
    /// the texts of two text blocks (7.7).
    #[must_use]
    pub fn plain_text(&self) -> String {
        let mut blocks = Vec::new();
        collect_text_blocks(&self.0, &mut blocks);
        blocks.join("\n")
    }

    /// True when it has no text node with a character other than a tab, a line break or a space,
    /// and no image (7.7).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !has_content(&self.0)
    }
}

fn empty_document() -> Value {
    serde_json::json!({ "type": "doc", "content": [ { "type": "paragraph" } ] })
}

fn node_type(node: &Value) -> Option<&str> {
    node.get("type").and_then(Value::as_str)
}

fn children(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The text of every text block (`paragraph`, `heading`, `codeBlock`) that has a text node.
fn collect_text_blocks(node: &Value, blocks: &mut Vec<String>) {
    match node_type(node) {
        Some("paragraph" | "heading" | "codeBlock") => {
            let mut text = String::new();
            let mut has_text = false;
            for child in children(node) {
                match node_type(child) {
                    Some("text") => {
                        if let Some(part) = child.get("text").and_then(Value::as_str) {
                            text.push_str(part);
                            has_text = true;
                        }
                    }
                    Some("hardBreak") => text.push('\n'),
                    _ => {}
                }
            }
            if has_text {
                blocks.push(text);
            }
        }
        _ => {
            for child in children(node) {
                collect_text_blocks(child, blocks);
            }
        }
    }
}

fn has_content(node: &Value) -> bool {
    match node_type(node) {
        Some("image") => true,
        Some("text") => node
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !trim_blank(text).is_empty()),
        _ => children(node).iter().any(has_content),
    }
}

/// The value of a link field (6.10).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Link {
    Page {
        leaf: LeafId,
        text: Option<String>,
    },
    Url {
        url: String,
        new_tab: bool,
        text: Option<String>,
    },
    Email {
        email: String,
        text: Option<String>,
    },
    Phone {
        phone: String,
        text: Option<String>,
    },
}

impl Link {
    /// The link of a stored object: a known `type` and a non-empty string target.
    fn read(value: &Value) -> Option<Link> {
        let object = value.as_object()?;
        let text = object
            .get("text")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let target = |member: &str| {
            object
                .get(member)
                .and_then(Value::as_str)
                .filter(|target| !target.is_empty())
                .map(str::to_owned)
        };
        Some(match object.get("type").and_then(Value::as_str)? {
            "page" => Link::Page {
                leaf: LeafId::parse(&target("leaf")?)?,
                text,
            },
            "url" => Link::Url {
                url: target("url")?,
                new_tab: object
                    .get("new_tab")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                text,
            },
            "email" => Link::Email {
                email: target("email")?,
                text,
            },
            "phone" => Link::Phone {
                phone: target("phone")?,
                text,
            },
            _ => return None,
        })
    }

    /// The stored object: only the members of its type, `text` always present.
    fn write(&self) -> Value {
        let text = |text: &Option<String>| {
            text.as_deref()
                .filter(|text| !text.is_empty())
                .map_or(Value::Null, Value::from)
        };
        match self {
            Link::Page { leaf, text: t } => serde_json::json!({
                "type": "page", "leaf": leaf.to_string(), "text": text(t),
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

// --- Field types --------------------------------------------------------------------------------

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
                max: count(attrs.max),
            },
            Value::from(""),
        )
    }

    fn __default(value: &str) -> Value {
        Value::from(value)
    }

    fn __read(value: &Value) -> Option<Self> {
        value.as_str().map(str::to_owned)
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
        described(
            FieldKind::RichText(RichTextProfile::from_features(
                attrs.allow,
                attrs.deny,
                attrs.headings,
                attrs.link_types,
            )),
            empty_document(),
        )
    }

    fn __default(_: &NoDefault) -> Value {
        Value::Null
    }

    fn __read(value: &Value) -> Option<Self> {
        (node_type(value) == Some("doc")).then(|| RichText(value.clone()))
    }

    fn __zero() -> Self {
        RichText::empty()
    }

    fn __write(&self) -> Value {
        self.0.clone()
    }
}

/// An integer of a stored value: a number with a zero fractional part inside the integer range.
fn read_integer(value: &Value) -> Option<i64> {
    if let Some(integer) = value.as_i64() {
        return (integer.unsigned_abs() <= 9_007_199_254_740_991).then_some(integer);
    }
    let number = value.as_f64()?;
    // A whole number within the integer range converts without loss.
    (number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER).then_some(number as i64)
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
        read_integer(value)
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
        if value.is_null() {
            return Some(None);
        }
        read_integer(value).map(Some)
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
        value.as_f64()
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
        if value.is_null() {
            return Some(None);
        }
        value.as_f64().map(Some)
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
        value.as_bool()
    }

    fn __zero() -> Self {
        false
    }

    fn __write(&self) -> Value {
        Value::Bool(*self)
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<DateTime<Utc>> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<DateTime<Utc>> {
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
        match value {
            Value::Null => Some(None),
            Value::String(text) => DateTime::parse_from_rfc3339(text)
                .ok()
                .map(|time| Some(time.with_timezone(&Utc))),
            _ => None,
        }
    }

    fn __zero() -> Self {
        None
    }

    /// `YYYY-MM-DDTHH:MM:SSZ`: UTC with whole seconds.
    fn __write(&self) -> Value {
        self.map_or(Value::Null, |time| {
            Value::from(time.to_rfc3339_opts(SecondsFormat::Secs, true))
        })
    }
}

#[diagnostic::do_not_recommend]
impl FieldValue for Option<NaiveDate> {}
#[diagnostic::do_not_recommend]
impl SealedFieldValue for Option<NaiveDate> {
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
        match value {
            Value::Null => Some(None),
            Value::String(text) if text.len() == 10 => {
                NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().map(Some)
            }
            _ => None,
        }
    }

    fn __zero() -> Self {
        None
    }

    /// `YYYY-MM-DD`.
    fn __write(&self) -> Value {
        self.map_or(Value::Null, |date| {
            Value::from(date.format("%Y-%m-%d").to_string())
        })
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
        match value {
            Value::Null => Some(None),
            Value::String(text) => Some(Some(Email(text.clone()))),
            _ => None,
        }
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
    value.as_str().and_then(E::from_value)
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
        if value.is_null() {
            return Some(None);
        }
        read_option(value).map(Some)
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

    fn __read(value: &Value) -> Option<Self> {
        value
            .as_array()
            .map(|elements| elements.iter().filter_map(read_option).collect())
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
        match value {
            Value::Null => Some(None),
            Value::String(text) => LeafId::parse(text).map(|id| Some(Rel::new(id))),
            _ => None,
        }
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
        value.as_array().map(|elements| {
            elements
                .iter()
                .filter_map(|element| element.as_str().and_then(LeafId::parse).map(Rel::new))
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
        match value {
            Value::Null => Some(None),
            Value::String(text) => AssetId::parse(text).map(Some),
            _ => None,
        }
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
        value.as_array().map(|elements| {
            elements
                .iter()
                .filter_map(|element| element.as_str().and_then(AssetId::parse))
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
        if value.is_null() {
            return Some(None);
        }
        Link::read(value).map(Some)
    }

    fn __zero() -> Self {
        None
    }

    fn __write(&self) -> Value {
        self.as_ref().map_or(Value::Null, Link::write)
    }
}

/// The `_uid` of a stored block or list item.
fn item_uid(object: &Map<String, Value>) -> Option<Uid> {
    object
        .get("_uid")
        .and_then(Value::as_str)
        .and_then(Uid::parse)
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
                    let uid = item_uid(object)?;
                    let type_handle = object.get("_type").and_then(Value::as_str)?;
                    let value = E::from_block(type_handle, object)?;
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
    type DefaultArg = NoDefault;

    fn __describe(builder: &mut SchemaBuilder, attrs: &FieldAttrs<'_>) -> FieldDescription {
        let group = builder.group::<G>();
        described(
            FieldKind::List {
                group,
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
        Some(List(
            elements
                .iter()
                .filter_map(|element| {
                    let object = element.as_object()?;
                    let uid = item_uid(object)?;
                    Some(Item {
                        uid,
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
        let link = Link::read(&stored).expect("a link");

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
            Link::read(&json!({ "type": "page", "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10", "text": "Go" }))
                .map(|link| link.write()),
            Some(json!({ "type": "page", "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10", "text": "Go" }))
        );
        assert_eq!(Link::read(&json!({ "type": "fax", "fax": "1" })), None);
        assert_eq!(Link::read(&json!({ "type": "url", "url": "" })), None);
    }

    #[test]
    fn times_are_written_in_utc_with_whole_seconds() {
        let time =
            <Option<DateTime<Utc>>>::__read(&json!("2026-12-03T10:15:30+01:00")).expect("readable");
        assert_eq!(time.__write(), json!("2026-12-03T09:15:30Z"));

        let date = <Option<NaiveDate>>::__read(&json!("2026-02-28")).expect("readable");
        assert_eq!(date.__write(), json!("2026-02-28"));
        assert_eq!(<Option<NaiveDate>>::__read(&json!("2026-02-30")), None);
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

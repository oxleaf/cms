//! The read form of a stored document: `blank`, `read`, `same` and `title_of`, and the read of one
//! stored value per field kind.
//!
//! The functions at the bottom of this file are the one implementation of "readable" and of the
//! canonical shape of each field kind. `read` uses them, and so do the typed reads of
//! `crate::schema::values` (`T::from_fields` is the typed value of the read form), so the two can
//! never disagree.
//!
//! A readable value is returned in its canonical shape: an integer as a JSON integer (`5.0` reads
//! as `5`), a decimal as a JSON float, a time in UTC with whole seconds, a multi-select without
//! duplicates in declaration order, an identifier in lowercase, a link with only the members of its
//! type, a block or list item with a lowercase `_uid` and exactly its fields, rich text sanitized
//! for the field's profile (`sanitize.rs`). Rules that are not about shape (lengths, ranges,
//! maximum counts, duplicates in a relation) are not applied.

use laravel::time::Timestamp;
use laravel::time::civil::{Date, Time};
use laravel::time::tz::Offset;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::sanitize::sanitize;
use crate::id::{AssetId, LeafId, parse_uuid};
use crate::schema::description::{
    ContentTypeDef, FieldDef, FieldKind, MAX_SAFE_INTEGER, OptionDef, Precision,
};
use crate::schema::rich_text::RichTextProfile;
use crate::schema::values::{Embed, EmbedStatus, Link, Poster, PosterSource};
use crate::schema::{Fields, SchemaDescription, SchemaError};

impl SchemaDescription {
    /// A new document: every field of the content type at its default (the implicit title field
    /// at `""`, an embedded struct at the object of its fields' defaults).
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn blank(&self, content_type: &str) -> Result<Fields, SchemaError> {
        let def = self.known(content_type)?;
        Ok(def
            .fields
            .iter()
            .map(|field| (field.handle.clone(), field.default.clone()))
            .collect())
    }

    /// The read form of a stored document: exactly the fields of the content type, in the
    /// description's order, each with its readable value in its canonical shape or else its
    /// default. Keys the description does not know are left out (they stay in storage). Blocks
    /// and list items that are not objects or lack a valid `_uid`, and blocks of a type the field
    /// does not allow, are left out. Idempotent.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn read(&self, content_type: &str, stored: &Fields) -> Result<Fields, SchemaError> {
        let def = self.known(content_type)?;
        Ok(self.read_fields(&def.fields, stored))
    }

    /// True when the two stored documents have equal read forms (key order aside).
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn same(&self, content_type: &str, a: &Fields, b: &Fields) -> Result<bool, SchemaError> {
        Ok(self.read(content_type, a)? == self.read(content_type, b)?)
    }

    /// The title of a stored document: the read form of its title field, unchanged. Never
    /// fails: the empty string for an empty title and for a content type the description does
    /// not know.
    #[must_use]
    pub fn title_of(&self, content_type: &str, document: &Fields) -> String {
        let Some(field) = self
            .content_type(content_type)
            .and_then(|def| def.field(&def.title))
        else {
            return String::new();
        };
        match self.read_field(field, document.get(&field.handle)) {
            Value::String(title) => title,
            _ => String::new(),
        }
    }

    /// The content type, or [`SchemaError::UnknownContentType`].
    pub(crate) fn known(&self, content_type: &str) -> Result<&ContentTypeDef, SchemaError> {
        self.content_type(content_type)
            .ok_or_else(|| SchemaError::UnknownContentType(content_type.to_owned()))
    }

    /// The read form of an object that holds `fields`: a document, an embedded struct, or the
    /// fields of a block or list item (without `_uid` and `_type`).
    pub(crate) fn read_fields(&self, fields: &[FieldDef], stored: &Map<String, Value>) -> Fields {
        fields
            .iter()
            .map(|field| {
                let value = self.read_field(field, stored.get(&field.handle));
                (field.handle.clone(), value)
            })
            .collect()
    }

    /// The read form of one field: its readable stored value, else its default.
    pub(crate) fn read_field(&self, field: &FieldDef, stored: Option<&Value>) -> Value {
        stored
            .and_then(|value| self.readable(&field.kind, value))
            .unwrap_or_else(|| field.default.clone())
    }

    /// The read form of a stored value of a field kind; `None` when it is unreadable.
    pub(crate) fn readable(&self, kind: &FieldKind, value: &Value) -> Option<Value> {
        match kind {
            FieldKind::Text { .. } => text(value).map(Value::from),
            FieldKind::RichText(profile) => {
                Some(rich_text(value, profile, &self.rich_text().mark_order))
            }
            FieldKind::Number {
                integer: true,
                nullable,
                ..
            } => or_null(value, *nullable, |value| integer(value).map(Value::from)),
            FieldKind::Number {
                integer: false,
                nullable,
                ..
            } => or_null(value, *nullable, |value| decimal(value).map(Value::from)),
            FieldKind::Boolean => boolean(value).map(Value::Bool),
            FieldKind::DateTime {
                precision: Precision::DateTime,
            } => or_null(value, true, |value| {
                date_time(value).map(|time| Value::from(format_date_time(&time)))
            }),
            FieldKind::DateTime {
                precision: Precision::Date,
            } => or_null(value, true, |value| {
                date(value).map(|date| Value::from(format_date(&date)))
            }),
            FieldKind::Email => or_null(value, true, |value| text(value).map(Value::from)),
            FieldKind::Select { options, nullable } => or_null(value, *nullable, |value| {
                option(value, |text| {
                    options.iter().find(|option| option.value == text)
                })
                .map(|option| Value::from(option.value.as_str()))
            }),
            FieldKind::MultiSelect { options, .. } => chosen(value, options).map(|chosen| {
                Value::Array(
                    chosen
                        .into_iter()
                        .filter_map(|index| options.get(index))
                        .map(|option| Value::from(option.value.as_str()))
                        .collect(),
                )
            }),
            FieldKind::Relation { multiple, .. } | FieldKind::Asset { multiple, .. } => {
                if *multiple {
                    identifiers(value)
                        .map(|ids| Value::Array(ids.iter().map(identifier_value).collect()))
                } else {
                    or_null(value, true, |value| {
                        identifier(value).map(|id| identifier_value(&id))
                    })
                }
            }
            FieldKind::Link { .. } => {
                link(value).map(|link| link.as_ref().map_or(Value::Null, Link::write))
            }
            FieldKind::Embed => {
                embed(value).map(|embed| embed.as_ref().map_or(Value::Null, Embed::write))
            }
            FieldKind::Blocks { blocks, .. } => self.read_blocks(value, blocks),
            FieldKind::Struct { group } => value
                .as_object()
                .map(|object| Value::Object(self.read_fields(self.group_fields(group), object))),
            FieldKind::List { group, .. } => self.read_items(value, group),
        }
    }

    /// The fields of a field group; none when the description does not know it.
    pub(crate) fn group_fields(&self, group: &str) -> &[FieldDef] {
        self.group(group).map_or(&[], |def| def.fields.as_slice())
    }

    /// The fields of a block type; none when the description does not know it.
    pub(crate) fn block_fields(&self, block: &str) -> &[FieldDef] {
        self.block(block).map_or(&[], |def| def.fields.as_slice())
    }

    /// The read form of a blocks field: the elements that are objects with a valid `_uid` and an
    /// allowed `_type`, each as `{ _uid, _type, <its fields> }`.
    fn read_blocks(&self, value: &Value, allowed: &[String]) -> Option<Value> {
        let elements = value.as_array()?;
        let blocks = elements.iter().filter_map(|element| {
            let object = element.as_object()?;
            let uid = item_uid(object)?;
            let block_type =
                block_type(object).filter(|handle| allowed.iter().any(|a| a == handle))?;
            let mut block = Map::new();
            block.insert("_uid".to_owned(), identifier_value(&uid));
            block.insert("_type".to_owned(), Value::from(block_type));
            block.extend(self.read_fields(self.block_fields(block_type), object));
            Some(Value::Object(block))
        });
        Some(Value::Array(blocks.collect()))
    }

    /// The read form of a list of structs: the elements that are objects with a valid `_uid`, each
    /// as `{ _uid, <the group's fields> }`.
    fn read_items(&self, value: &Value, group: &str) -> Option<Value> {
        let elements = value.as_array()?;
        let fields = self.group_fields(group);
        let items = elements.iter().filter_map(|element| {
            let object = element.as_object()?;
            let uid = item_uid(object)?;
            let mut item = Map::new();
            item.insert("_uid".to_owned(), identifier_value(&uid));
            item.extend(self.read_fields(fields, object));
            Some(Value::Object(item))
        });
        Some(Value::Array(items.collect()))
    }
}

/// `null` where the field has an empty value (`nullable`), else the readable value of `read`.
fn or_null(
    value: &Value,
    nullable: bool,
    read: impl FnOnce(&Value) -> Option<Value>,
) -> Option<Value> {
    if value.is_null() {
        nullable.then_some(Value::Null)
    } else {
        read(value)
    }
}

/// An identifier as stored: 36 lowercase characters with hyphens.
pub(crate) fn identifier_value(id: &Uuid) -> Value {
    Value::from(id.to_string())
}

// Shared with the typed reads of `crate::schema::values`. Each returns `None` for an unreadable
// value.

/// A readable value of a field kind with an empty value `null`: `Some(None)` for `null`.
pub(crate) fn nullable<T>(
    value: &Value,
    read: impl FnOnce(&Value) -> Option<T>,
) -> Option<Option<T>> {
    if value.is_null() {
        Some(None)
    } else {
        read(value).map(Some)
    }
}

/// Text and email: a JSON string.
pub(crate) fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

/// Rich text: the stored value sanitized for the field's profile, with its mark sets in
/// `mark_order`. Every value is readable: one that is not an object with `"type": "doc"` reads as
/// the empty document, the default of every rich text field.
pub(crate) fn rich_text<S: AsRef<str>>(
    value: &Value,
    profile: &RichTextProfile,
    mark_order: &[S],
) -> Value {
    sanitize(value, profile, mark_order)
}

/// An integer field: a JSON number with a zero fractional part inside -(2^53 - 1) to 2^53 - 1.
pub(crate) fn integer(value: &Value) -> Option<i64> {
    if let Some(integer) = value.as_i64() {
        // 2^53 - 1 is exact as an f64 and as an integer.
        return (integer.unsigned_abs() <= MAX_SAFE_INTEGER as u64).then_some(integer);
    }
    let number = value.as_f64()?;
    // A whole number within the range converts without loss.
    (number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER).then_some(number as i64)
}

/// A decimal field: any JSON number (JSON numbers are finite), as a double.
pub(crate) fn decimal(value: &Value) -> Option<f64> {
    value.as_f64()
}

/// A boolean: `true` or `false`.
pub(crate) fn boolean(value: &Value) -> Option<bool> {
    value.as_bool()
}

/// A time of precision `date-time`: a string that the input rule accepts, in UTC.
pub(crate) fn date_time(value: &Value) -> Option<Timestamp> {
    value.as_str().and_then(parse_date_time)
}

/// A date of precision `date`: a string that the input rule accepts.
pub(crate) fn date(value: &Value) -> Option<Date> {
    value.as_str().and_then(parse_date)
}

/// A select: a string that `find` knows as an option value.
pub(crate) fn option<T>(value: &Value, find: impl FnOnce(&str) -> Option<T>) -> Option<T> {
    value.as_str().and_then(find)
}

/// A multi-select: an array, whose elements that are not option values are dropped. Returns the
/// positions of the chosen options in declaration order, each once (the stored shape).
pub(crate) fn chosen(value: &Value, options: &[OptionDef]) -> Option<Vec<usize>> {
    let elements = value.as_array()?;
    let mut chosen: Vec<usize> = elements
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|text| options.iter().position(|option| option.value == text))
        .collect();
    chosen.sort_unstable();
    chosen.dedup();
    Some(chosen)
}

/// A single relation or asset: a UUID string of 36 characters with hyphens, in any letter case. The
/// same test decides whether a `_uid` is valid.
pub(crate) fn identifier(value: &Value) -> Option<Uuid> {
    value.as_str().and_then(parse_uuid)
}

/// A multiple relation or asset: an array, whose elements that are not UUID strings are
/// dropped. Duplicates stay (a rule, not a shape).
pub(crate) fn identifiers(value: &Value) -> Option<Vec<Uuid>> {
    value
        .as_array()
        .map(|elements| elements.iter().filter_map(identifier).collect())
}

/// The `_uid` of a stored block or list item, when it is valid.
pub(crate) fn item_uid(object: &Map<String, Value>) -> Option<Uuid> {
    object.get("_uid").and_then(identifier)
}

/// The `_type` of a stored block, when it is a string.
pub(crate) fn block_type(object: &Map<String, Value>) -> Option<&str> {
    object.get("_type").and_then(Value::as_str)
}

/// A link: `null` (`Some(None)`), or an object with a known `type` whose target is complete, in its
/// canonical form: only the members of its type, `text` a non-empty string or `null`, `new_tab` a
/// boolean (missing or of another type: `false`), `leaf` and `asset` lowercase UUID strings.
/// Trim the optional `suffix` and the required `url`, `email` or `phone` target.
pub(crate) fn link(value: &Value) -> Option<Option<Link>> {
    if value.is_null() {
        return Some(None);
    }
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
            .map(trim_blank)
            .filter(|target| !target.is_empty())
            .map(str::to_owned)
    };
    let new_tab = object
        .get("new_tab")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let link = match object.get("type").and_then(Value::as_str)? {
        "page" => Link::Page {
            leaf: LeafId::from_uuid(object.get("leaf").and_then(identifier)?).ok()?,
            suffix: target("suffix"),
            new_tab,
            text,
        },
        "asset" => Link::Asset {
            asset: AssetId::from_uuid(object.get("asset").and_then(identifier)?).ok()?,
            new_tab,
            text,
        },
        "url" => Link::Url {
            url: target("url")?,
            new_tab,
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
    };
    Some(Some(link))
}

/// An embed's read form: a known provider, an identifier and a URL are needed; every other member
/// reads as its default when it is missing or does not fit (content-model.md 6.14).
pub(crate) fn embed(value: &Value) -> Option<Option<Embed>> {
    if value.is_null() {
        return Some(None);
    }
    let object = value.as_object()?;
    let text = |member: &str| object.get(member).and_then(Value::as_str);
    let count = |member: &str| {
        object
            .get(member)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    let provider =
        text("provider").filter(|provider| crate::schema::embed::PROVIDERS.contains(provider))?;
    let id = text("id").filter(|id| !id.is_empty())?;
    let url = text("url").filter(|url| !url.is_empty())?;
    let poster = object
        .get("poster")
        .and_then(Value::as_object)
        .and_then(|poster| {
            Some(Poster {
                asset: AssetId::from_uuid(poster.get("asset").and_then(identifier)?).ok()?,
                source: match poster.get("source").and_then(Value::as_str) {
                    Some("provider") => PosterSource::Provider,
                    _ => PosterSource::Custom,
                },
            })
        });
    Some(Some(Embed {
        provider: provider.to_owned(),
        id: id.to_owned(),
        url: url.to_owned(),
        start: count("start"),
        hash: text("hash")
            .filter(|hash| !hash.is_empty())
            .map(str::to_owned),
        title: text("title").unwrap_or_default().to_owned(),
        caption: text("caption")
            .filter(|caption| !caption.is_empty())
            .map(str::to_owned),
        aspect_ratio: text("aspect_ratio")
            .filter(|ratio| aspect_ratio(ratio))
            .unwrap_or(DEFAULT_ASPECT_RATIO)
            .to_owned(),
        duration: count("duration"),
        poster,
        status: text("status")
            .and_then(EmbedStatus::from_wire)
            .unwrap_or(EmbedStatus::Pending),
        fetched_at: text("fetched_at").and_then(|at| crate::time::parse(at).ok()),
    }))
}

/// The aspect ratio an embed has until its metadata gives one.
pub(crate) const DEFAULT_ASPECT_RATIO: &str = "16/9";

/// Whether a text is an aspect ratio: `width/height`, two whole numbers from 1 to 10,000 in ASCII
/// digits without a sign or leading zeros, as `@oxleaf/core` reads it.
pub(crate) fn aspect_ratio(text: &str) -> bool {
    text.split_once('/').is_some_and(|(width, height)| {
        [width, height].iter().all(|part| {
            !part.starts_with('0')
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part
                    .parse::<u32>()
                    .is_ok_and(|value| (1..=10_000).contains(&value))
        })
    })
}

/// The text without leading and trailing U+0009, U+000A, U+000D and U+0020.
pub(crate) fn trim_blank(text: &str) -> &str {
    text.trim_matches(['\t', '\n', '\r', ' '])
}

/// The value of the ASCII digits at `range`; `None` when a byte is not a digit or the range is
/// outside the text.
fn digits(bytes: &[u8], range: std::ops::Range<usize>) -> Option<u32> {
    bytes.get(range)?.iter().try_fold(0_u32, |number, byte| {
        byte.is_ascii_digit()
            .then(|| number * 10 + u32::from(byte - b'0'))
    })
}

/// `YYYY-MM-DD` at the start of `bytes`: a date that exists, in the years 0001 to 9999.
fn full_date(bytes: &[u8]) -> Option<Date> {
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = digits(bytes, 0..4).filter(|year| (1..=9999).contains(year))?;
    let month = digits(bytes, 5..7)?;
    let day = digits(bytes, 8..10)?;
    Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
    )
    .ok()
}

/// Precision `date`: exactly `YYYY-MM-DD` of a date that exists, from 0001-01-01 to 9999-12-30.
/// The bound is that of [`midnight_utc`]: a date's index value is its midnight in UTC.
pub(crate) fn parse_date(text: &str) -> Option<Date> {
    let bytes = text.as_bytes();
    if bytes.len() == 10 {
        full_date(bytes).filter(|date| midnight_utc(*date).is_some())
    } else {
        None
    }
}

/// A date's midnight in UTC, its index value. `None` for 9999-12-31: a `Timestamp` ends at
/// 9999-12-30T22:00:00.999999999Z, so that every instant has a civil time at every offset.
pub(crate) fn midnight_utc(date: Date) -> Option<Timestamp> {
    Offset::UTC
        .to_timestamp(date.to_datetime(Time::midnight()))
        .ok()
}

/// Precision `date-time`: the `date-time` production of RFC 3339 section 5.6 (`T` and `Z` in
/// either case, as its note allows), with `Z` or a numeric offset, converted to UTC with the
/// fractional seconds dropped (not rounded). The years of the given time and of its UTC time are
/// 0001 to 9999, so the stored form reads back, and the UTC time is at most
/// 9999-12-30T22:00:00Z, where a `Timestamp` ends. A space separator, missing seconds, a leap
/// second (`:60`, which the admin's JavaScript cannot represent) and anything else are refused.
pub(crate) fn parse_date_time(text: &str) -> Option<Timestamp> {
    let bytes = text.as_bytes();
    let date = full_date(bytes)?;
    if !matches!(bytes.get(10), Some(b'T' | b't'))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    let hour = digits(bytes, 11..13).filter(|hour| *hour <= 23)?;
    let minute = digits(bytes, 14..16).filter(|minute| *minute <= 59)?;
    let second = digits(bytes, 17..19).filter(|second| *second <= 59)?;

    let mut at = 19;
    if bytes.get(at) == Some(&b'.') {
        let fraction = bytes
            .get(at + 1..)?
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if fraction == 0 {
            return None;
        }
        at += 1 + fraction;
    }
    let offset = match bytes.get(at)? {
        b'Z' | b'z' => {
            at += 1;
            0
        }
        sign @ (b'+' | b'-') => {
            let hours = digits(bytes, at + 1..at + 3).filter(|hours| *hours <= 23)?;
            let minutes = digits(bytes, at + 4..at + 6).filter(|minutes| *minutes <= 59)?;
            if bytes.get(at + 3) != Some(&b':') {
                return None;
            }
            at += 6;
            let seconds = i32::try_from(hours * 3600 + minutes * 60).ok()?;
            if *sign == b'-' { -seconds } else { seconds }
        }
        _ => return None,
    };
    if at != bytes.len() {
        return None;
    }

    let time = Time::new(
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second).ok()?,
        0,
    )
    .ok()?;
    let utc = Offset::from_seconds(offset)
        .ok()?
        .to_timestamp(date.to_datetime(time))
        .ok()?;
    (1..=9999)
        .contains(&Offset::UTC.to_datetime(utc).year())
        .then_some(utc)
}

/// A time as stored: `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn format_date_time(time: &Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A date as stored: `YYYY-MM-DD`.
pub(crate) fn format_date(date: &Date) -> String {
    date.strftime("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_date_time_follows_rfc_3339_and_is_stored_in_utc_with_whole_seconds() {
        let utc = |text: &str| parse_date_time(text).map(|time| format_date_time(&time));

        assert_eq!(
            utc("2026-12-03T10:15:30.750+01:00").as_deref(),
            Some("2026-12-03T09:15:30Z")
        );
        assert_eq!(
            utc("2026-12-03t09:15:30z").as_deref(),
            Some("2026-12-03T09:15:30Z")
        );
        assert_eq!(
            utc("2026-12-31T23:30:00-01:00").as_deref(),
            Some("2027-01-01T00:30:00Z")
        );
        assert_eq!(
            utc("0001-01-01T00:00:00Z").as_deref(),
            Some("0001-01-01T00:00:00Z")
        );
        // The last time a `Timestamp` holds, given in UTC and at an offset east of it.
        assert_eq!(
            utc("9999-12-30T22:00:00.999Z").as_deref(),
            Some("9999-12-30T22:00:00Z")
        );
        assert_eq!(
            utc("9999-12-31T03:00:00+05:00").as_deref(),
            Some("9999-12-30T22:00:00Z")
        );
        for refused in [
            "9999-12-30T22:00:01Z",
            "9999-12-31T00:00:00Z",
            "9999-12-31T23:59:59Z",
            "9999-12-31T03:00:01+05:00",
            "2026-13-01T00:00:00Z",
            "2026-12-03T10:15",
            "2026-12-03 10:15:30Z",
            "2026-12-03T10:15:30",
            "2026-12-03T10:15:60Z",
            "2026-12-03T24:00:00Z",
            "2026-12-03T10:15:30.Z",
            "2026-12-03T10:15:30+0100",
            "2026-12-03T10:15:30+01:00 ",
            "2026-02-30T00:00:00Z",
            "0000-01-01T00:00:00Z",
            "0001-01-01T00:30:00+01:00",
            "9999-12-31T23:30:00-01:00",
            "+2026-12-03T10:15:30Z",
            "tomorrow",
            "",
        ] {
            assert_eq!(utc(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_date_is_exactly_yyyy_mm_dd_of_a_date_that_exists() {
        assert_eq!(
            parse_date("2026-02-28")
                .map(|date| format_date(&date))
                .as_deref(),
            Some("2026-02-28")
        );
        for bound in ["0001-01-01", "9999-12-30"] {
            assert_eq!(
                parse_date(bound).map(|date| format_date(&date)).as_deref(),
                Some(bound)
            );
        }
        for refused in [
            "9999-12-31",
            "2026-02-30",
            "2026-02-28T00:00:00Z",
            "2026-2-28",
            "26-02-28",
            "0000-01-01",
            "２０２６-02-28",
        ] {
            assert_eq!(parse_date(refused), None, "{refused}");
        }
    }

    #[test]
    fn an_integer_is_whole_and_inside_the_integer_range() {
        assert_eq!(integer(&json!(5)), Some(5));
        assert_eq!(integer(&json!(5.0)), Some(5));
        assert_eq!(
            integer(&json!(-9_007_199_254_740_991_i64)),
            Some(-9_007_199_254_740_991)
        );
        assert_eq!(integer(&json!(9_007_199_254_740_992_i64)), None);
        assert_eq!(integer(&json!(9_007_199_254_740_992.0)), None);
        assert_eq!(integer(&json!(u64::MAX)), None);
        assert_eq!(integer(&json!(2.5)), None);
        assert_eq!(integer(&json!("5")), None);
    }

    #[test]
    fn a_link_reads_in_its_canonical_form() {
        let read =
            |value: Value| link(&value).map(|link| link.as_ref().map_or(Value::Null, Link::write));

        assert_eq!(
            read(
                json!({ "type": "url", "url": " https://example.com/a ", "text": "", "leaf": "x" })
            ),
            Some(
                json!({ "type": "url", "url": "https://example.com/a", "new_tab": false, "text": null })
            )
        );
        assert_eq!(
            read(
                json!({ "type": "page", "leaf": "9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10", "text": 5 })
            ),
            Some(
                json!({ "type": "page", "leaf": "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10", "text": null })
            )
        );
        assert_eq!(read(json!(null)), Some(Value::Null));
        for unreadable in [
            json!({ "type": "fax", "fax": "1" }),
            json!({ "type": "url", "url": "  " }),
            json!({ "type": "page", "leaf": "person-1" }),
            json!({ "type": "email" }),
            json!("https://example.com"),
        ] {
            assert_eq!(read(unreadable.clone()), None, "{unreadable}");
        }
    }

    #[test]
    fn a_multi_select_reads_without_duplicates_in_declaration_order() {
        let options: Vec<OptionDef> = ["red", "green", "blue"]
            .into_iter()
            .map(|value| OptionDef {
                value: value.to_owned(),
                label: value.into(),
            })
            .collect();

        assert_eq!(
            chosen(&json!(["blue", "red", "purple", "blue", 3]), &options),
            Some(vec![0, 2])
        );
        assert_eq!(chosen(&json!("red"), &options), None);
    }
}

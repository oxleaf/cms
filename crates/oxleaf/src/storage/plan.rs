//! The index plan and extraction: which fields of a content type feed the typed indexes and the
//! search text, the fingerprints that tell whether stored derived rows were built with the current
//! plan, and the extraction of index values, references and search columns from a stored document.
//!
//! The plan is built once at boot from the schema description and from nothing else. Extraction
//! works on the tolerant read form (a missing or unreadable field has its default) and never fails:
//! a value of another JSON type, `null`, an empty string and an empty array give no row.

use std::collections::BTreeMap;

use laravel::time::{Timestamp, Unit};
use serde_json::{Value, json};

use super::document::{canonical_json, sha256_hex};
use super::limits::{MAX_SEARCH_TEXT_BYTES, MAX_TEXT_INDEX_CHARS};
use super::{Document, IndexKind};
use crate::schema::document::read::{midnight_utc, parse_date};
use crate::schema::{FieldDef, FieldKind, RefTarget, SchemaDescription, rich_text_plain};
use crate::site::SiteRegistry;

/// The version of the derivation rules (canonical JSON, typed indexes, relations and search): part
/// of every fingerprint. A release of Oxleaf that changes one of those rules increments it, so
/// every scope becomes stale and `oxleaf:index:rebuild` rewrites the derived rows.
pub const INDEX_PLAN_VERSION: u32 = 1;

/// One `#[indexed]` field of a content type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedField {
    /// The index key: the field handles from the content type down to the field, through embedded
    /// structs only, joined with `.`.
    pub key: String,
    /// The typed index table; `None` for rich text (searchable only) and for relation and asset
    /// fields (their references are in the relation index with or without `#[indexed]`).
    pub kind: Option<IndexKind>,
    /// One row per value: a multi-select, or a multiple relation or asset field.
    pub multi: bool,
    /// The value is part of the search text of the working draft: text, email and rich text.
    pub searchable: bool,
}

/// What `#[indexed]` does for the fields of every content type of a schema.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexPlan {
    types: BTreeMap<String, TypePlan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypePlan {
    fields: Vec<IndexedField>,
    fingerprint: String,
}

impl IndexPlan {
    /// Built once at boot from the schema description, and from nothing else.
    #[must_use]
    pub fn from_schema(schema: &SchemaDescription) -> IndexPlan {
        let types = schema
            .content_types()
            .iter()
            .map(|def| {
                let fields: Vec<IndexedField> = schema
                    .indexed_keys(&def.handle)
                    .into_iter()
                    .filter_map(|key| indexed_field(key.key, key.field))
                    .collect();
                let fingerprint = type_fingerprint(&def.title, &fields);
                (
                    def.handle.clone(),
                    TypePlan {
                        fields,
                        fingerprint,
                    },
                )
            })
            .collect();
        IndexPlan { types }
    }

    /// The indexed fields of a content type, in schema field order; empty for a content type the
    /// schema does not know.
    #[must_use]
    pub fn fields(&self, content_type: &str) -> &[IndexedField] {
        self.types
            .get(content_type)
            .map_or(&[], |plan| plan.fields.as_slice())
    }

    /// The fingerprint of a content type: the SHA-256 of the canonical JSON of `{"plan":
    /// INDEX_PLAN_VERSION, "title": <the title source>, "fields": [[key, kind, multi,
    /// searchable],...]}` with the fields in ascending key order. For a content type the schema
    /// does not know, the fingerprint of an empty plan without a title source.
    #[must_use]
    pub fn fingerprint(&self, content_type: &str) -> String {
        self.types.get(content_type).map_or_else(
            || type_fingerprint_of(&Value::Null, &[]),
            |plan| plan.fingerprint.clone(),
        )
    }

    /// The content types of the plan, ascending.
    pub(crate) fn content_types(&self) -> impl Iterator<Item = &str> {
        self.types.keys().map(String::as_str)
    }
}

/// The plan entry of an `#[indexed]` field; `None` for a field type that cannot be indexed (`link`,
/// `embed`, `blocks`, `struct`, `list`), which a description may mark anyway; the mark is ignored.
fn indexed_field(key: String, field: &FieldDef) -> Option<IndexedField> {
    let (kind, multi, searchable) = match &field.kind {
        FieldKind::Text { .. } | FieldKind::Email => (Some(IndexKind::Text), false, true),
        FieldKind::Select { .. } => (Some(IndexKind::Text), false, false),
        FieldKind::MultiSelect { .. } => (Some(IndexKind::Text), true, false),
        FieldKind::Number { .. } => (Some(IndexKind::Number), false, false),
        FieldKind::Boolean => (Some(IndexKind::Bool), false, false),
        FieldKind::DateTime { .. } => (Some(IndexKind::DateTime), false, false),
        FieldKind::RichText(_) => (None, false, true),
        FieldKind::Relation { multiple, .. } | FieldKind::Asset { multiple, .. } => {
            (None, *multiple, false)
        }
        FieldKind::Link { .. }
        | FieldKind::Embed
        | FieldKind::Blocks { .. }
        | FieldKind::Struct { .. }
        | FieldKind::List { .. } => return None,
    };
    Some(IndexedField {
        key,
        kind,
        multi,
        searchable,
    })
}

/// The name of a typed index table's kind in a fingerprint.
const fn kind_name(kind: IndexKind) -> &'static str {
    match kind {
        IndexKind::Text => "text",
        IndexKind::Number => "number",
        IndexKind::Bool => "bool",
        IndexKind::DateTime => "datetime",
    }
}

fn type_fingerprint(title: &str, fields: &[IndexedField]) -> String {
    type_fingerprint_of(&Value::from(title), fields)
}

fn type_fingerprint_of(title: &Value, fields: &[IndexedField]) -> String {
    let mut sorted: Vec<&IndexedField> = fields.iter().collect();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    let fields: Vec<Value> = sorted
        .iter()
        .map(|field| {
            json!([
                field.key,
                field.kind.map(kind_name),
                field.multi,
                field.searchable
            ])
        })
        .collect();
    sha256_hex(
        canonical_json(&json!({
            "plan": INDEX_PLAN_VERSION,
            "title": title,
            "fields": fields,
        }))
        .as_bytes(),
    )
}

/// The site layout fingerprint (scope `*`): the SHA-256 of the canonical JSON of `{"plan":
/// INDEX_PLAN_VERSION, "groups": [[group, [site, ...]], ...]}` in the registry's order.
pub(crate) fn layout_fingerprint(sites: &SiteRegistry) -> String {
    let groups: Vec<Value> = sites
        .groups()
        .iter()
        .map(|group| {
            let handles: Vec<&str> = group.sites().iter().map(|site| site.handle()).collect();
            json!([group.handle(), handles])
        })
        .collect();
    sha256_hex(canonical_json(&json!({ "plan": INDEX_PLAN_VERSION, "groups": groups })).as_bytes())
}

/// One row of `oxleaf_index_text`: the exact value cut to 255 scalar values and its sort key.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextValue {
    pub(crate) field: String,
    pub(crate) ord: u32,
    pub(crate) value: String,
    pub(crate) sort_key: String,
}

/// One row of a typed index table other than the text table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IndexEntry<T> {
    pub(crate) field: String,
    pub(crate) ord: u32,
    pub(crate) value: T,
}

/// One row of `oxleaf_relations`, at its position `ord` in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReferenceRow {
    /// The index key of the field when the field path holds no `_uid`; otherwise `None`.
    pub(crate) field_key: Option<String>,
    pub(crate) field_path: String,
    /// The schema path of `field_path` (content-model.md): what a client labels it by.
    pub(crate) schema_path: String,
    pub(crate) target: RefTarget,
}

/// The three token columns of a search document and its title key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchColumns {
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) extra: String,
    pub(crate) title_key: String,
}

impl SearchColumns {
    /// The columns of a document whose title column holds `title` and nothing else: a placeholder.
    pub(crate) fn title_only(title: &str) -> SearchColumns {
        SearchColumns {
            title: token_string(title),
            text: String::new(),
            extra: String::new(),
            title_key: super::rows::sort_key(title),
        }
    }

    /// The tokens of the three columns together: what a document matches on in any column.
    pub(crate) fn all(&self) -> String {
        [&self.title, &self.text, &self.extra]
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// What a stored working draft or live version yields for the derived tables.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Extracted {
    pub(crate) content_type: String,
    pub(crate) text: Vec<TextValue>,
    pub(crate) number: Vec<IndexEntry<f64>>,
    pub(crate) datetime: Vec<IndexEntry<Timestamp>>,
    pub(crate) boolean: Vec<IndexEntry<bool>>,
    pub(crate) references: Vec<ReferenceRow>,
    /// The search document's columns: only for a working draft.
    pub(crate) search: Option<SearchColumns>,
}

impl Extracted {
    /// Index values, references and search columns of a stored document of `content_type`.
    /// `title` is the working draft's stored title, which feeds the search document; `None` for
    /// a live version, which has no search document.
    pub(crate) fn of(
        schema: &SchemaDescription,
        plan: &IndexPlan,
        content_type: &str,
        document: &Document,
        title: Option<&str>,
    ) -> Extracted {
        let read = schema
            .read(content_type, &document.fields)
            .unwrap_or_default();
        let mut extracted = Extracted {
            content_type: content_type.to_owned(),
            text: Vec::new(),
            number: Vec::new(),
            datetime: Vec::new(),
            boolean: Vec::new(),
            references: Vec::new(),
            search: None,
        };
        let mut search_tokens: Vec<String> = Vec::new();
        for field in plan.fields(content_type) {
            let Some(value) = schema.value_at(&read, &field.key) else {
                continue;
            };
            let key = &field.key;
            match field.kind {
                Some(IndexKind::Text) if field.multi => {
                    for (ord, item) in value.as_array().into_iter().flatten().enumerate() {
                        if let Some(text) = item.as_str().filter(|text| !text.is_empty()) {
                            extracted.text.push(text_value(key, ord, text));
                        }
                    }
                }
                Some(IndexKind::Text) => {
                    if let Some(text) = value.as_str().filter(|text| !text.is_empty()) {
                        extracted.text.push(text_value(key, 0, text));
                    }
                }
                Some(IndexKind::Number) => {
                    if let Some(number) = value.as_f64() {
                        extracted.number.push(single(key, number));
                    }
                }
                Some(IndexKind::Bool) => {
                    if let Some(flag) = value.as_bool() {
                        extracted.boolean.push(single(key, flag));
                    }
                }
                Some(IndexKind::DateTime) => {
                    let stored = schema.value_at(&document.fields, key);
                    if let Some(at) = date_time(value, stored) {
                        extracted.datetime.push(single(key, at));
                    }
                }
                None => {}
            }
            if field.searchable && title.is_some() {
                let text = match &field.kind {
                    Some(_) => value.as_str().map(str::to_owned),
                    None => Some(rich_text_plain(value)),
                };
                if let Some(text) = text {
                    search_tokens.extend(crate::search::tokens(&text));
                }
            }
        }
        extracted.references = schema
            .references(content_type, &document.fields)
            .unwrap_or_default()
            .into_iter()
            .map(|reference| {
                let field_path = reference.field.to_string();
                // The schema path differs from the field path exactly when a block or list item
                // `_uid` is in it.
                let field_key = (field_path == reference.schema_path).then(|| field_path.clone());
                ReferenceRow {
                    field_key,
                    field_path,
                    schema_path: reference.schema_path,
                    target: reference.target,
                }
            })
            .collect();
        if let Some(title) = title {
            extracted.search = Some(SearchColumns {
                title: token_string(title),
                text: cut_tokens(&search_tokens, MAX_SEARCH_TEXT_BYTES),
                extra: String::new(),
                title_key: super::rows::sort_key(title),
            });
        }
        extracted
    }

    /// The digest of these rows (`draft_derived`, `live_derived`): the SHA-256 of their canonical
    /// JSON. Equal digests mean equal derived rows, so a write may skip them.
    pub(crate) fn digest(&self) -> String {
        let text: Vec<Value> = self
            .text
            .iter()
            .map(|row| json!([row.field, row.ord, row.value, row.sort_key]))
            .collect();
        let number: Vec<Value> = self
            .number
            .iter()
            .map(|row| json!([row.field, row.ord, row.value]))
            .collect();
        let datetime: Vec<Value> = self
            .datetime
            .iter()
            .map(|row| json!([row.field, row.ord, digest_time(row.value)]))
            .collect();
        let boolean: Vec<Value> = self
            .boolean
            .iter()
            .map(|row| json!([row.field, row.ord, row.value]))
            .collect();
        let references: Vec<Value> = self
            .references
            .iter()
            .map(|row| {
                let (kind, id) = target_parts(row.target);
                json!([
                    row.field_key,
                    row.field_path,
                    row.schema_path,
                    kind,
                    id.to_string()
                ])
            })
            .collect();
        let search = self.search.as_ref().map(|search| {
            json!({ "title": search.title, "text": search.text, "title_key": search.title_key })
        });
        sha256_hex(
            canonical_json(&json!({
                "plan": INDEX_PLAN_VERSION,
                "content_type": self.content_type,
                "text": text,
                "number": number,
                "datetime": datetime,
                "bool": boolean,
                "references": references,
                "search": search,
            }))
            .as_bytes(),
        )
    }
}

/// A time in the digest of the derived rows: `2026-12-01T12:00:00.123Z`, whole milliseconds.
fn digest_time(at: Timestamp) -> String {
    format!("{:.3}", super::time::truncate(at))
}

/// The stored kind (`leaf` or `asset`) and identifier of a reference's target.
pub(crate) fn target_parts(target: RefTarget) -> (&'static str, uuid::Uuid) {
    match target {
        RefTarget::Leaf(leaf) => ("leaf", leaf.as_uuid()),
        RefTarget::Asset(asset) => ("asset", asset.as_uuid()),
    }
}

fn text_value(key: &str, ord: usize, text: &str) -> TextValue {
    TextValue {
        field: key.to_owned(),
        ord: u32::try_from(ord).unwrap_or(u32::MAX),
        value: text.chars().take(MAX_TEXT_INDEX_CHARS).collect(),
        sort_key: super::rows::sort_key(text),
    }
}

fn single<T>(key: &str, value: T) -> IndexEntry<T> {
    IndexEntry {
        field: key.to_owned(),
        ord: 0,
        value,
    }
}

/// A date-time index value: the read form's time in UTC (`YYYY-MM-DDTHH:MM:SSZ`, or a date of
/// precision `date` at midnight UTC), with the milliseconds of the stored string when it holds the
/// same time with a fraction (index values are in UTC, truncated to milliseconds; the read form
/// keeps whole seconds only).
fn date_time(read: &Value, stored: Option<&Value>) -> Option<Timestamp> {
    let text = read.as_str()?;
    // The read form holds only dates that have a midnight in UTC.
    let whole = match crate::time::parse(text) {
        Ok(at) => at,
        Err(_) => midnight_utc(parse_date(text)?)?,
    };
    if let Some(precise) = stored
        .and_then(Value::as_str)
        .and_then(|stored| crate::time::parse(stored).ok())
        && crate::clock::floor(precise, Unit::Second) == whole
    {
        return Some(super::time::truncate(precise));
    }
    Some(whole)
}

/// The search tokens of a text joined by single spaces.
pub(crate) fn token_string(text: &str) -> String {
    crate::search::tokens(text).join(" ")
}

/// Tokens joined by single spaces, cut at a token boundary to at most `max` bytes.
pub(crate) fn cut_tokens(tokens: &[String], max: usize) -> String {
    let mut out = String::new();
    for token in tokens {
        let needed = if out.is_empty() {
            token.len()
        } else {
            token.len() + 1
        };
        if out.len() + needed > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(token);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_text_is_cut_at_a_token_boundary() {
        let tokens: Vec<String> = ["ab", "cd", "ef"].map(str::to_owned).to_vec();

        assert_eq!(cut_tokens(&tokens, 8), "ab cd ef");
        assert_eq!(cut_tokens(&tokens, 7), "ab cd");
        assert_eq!(cut_tokens(&tokens, 2), "ab");
        assert_eq!(cut_tokens(&tokens, 1), "");
        assert_eq!(cut_tokens(&[], 10), "");
    }

    #[test]
    fn a_date_time_keeps_the_stored_milliseconds_of_the_same_second() {
        let read = Value::from("2026-11-05T10:00:00Z");
        let at = |text: &str| -> Timestamp { text.parse().expect("a time") };

        assert_eq!(
            date_time(&read, Some(&Value::from("2026-11-05T10:00:00.123456Z"))),
            Some(at("2026-11-05T10:00:00.123Z"))
        );
        assert_eq!(
            date_time(&read, Some(&Value::from("2026-11-05T10:00:00.1239Z"))),
            Some(at("2026-11-05T10:00:00.123Z"))
        );
        assert_eq!(
            date_time(&read, Some(&Value::from("2026-11-05T11:00:00+01:00"))),
            Some(at("2026-11-05T10:00:00Z"))
        );
        // A stored value the read form did not keep (another time) does not leak in.
        assert_eq!(
            date_time(&read, Some(&Value::from("2026-11-06T10:00:00.5Z"))),
            Some(at("2026-11-05T10:00:00Z"))
        );
        assert_eq!(
            date_time(&Value::from("2026-11-05"), None),
            Some(at("2026-11-05T00:00:00Z"))
        );
        // The last date the input rule accepts has an index value.
        assert_eq!(
            date_time(&Value::from("9999-12-30"), None),
            Some(at("9999-12-30T00:00:00Z"))
        );
        assert_eq!(date_time(&Value::Null, None), None);
        assert_eq!(date_time(&Value::from("not a date"), None), None);
    }

    #[test]
    fn a_fingerprint_follows_the_fields_in_key_order_and_the_title_source() {
        let field = |key: &str, kind: Option<IndexKind>| IndexedField {
            key: key.to_owned(),
            kind,
            multi: false,
            searchable: false,
        };
        let a = [field("b", Some(IndexKind::Text)), field("a", None)];
        let b = [field("a", None), field("b", Some(IndexKind::Text))];

        assert_eq!(type_fingerprint("title", &a), type_fingerprint("title", &b));
        assert_ne!(type_fingerprint("title", &a), type_fingerprint("name", &a));
        assert_ne!(
            type_fingerprint("title", &a),
            type_fingerprint("title", &a[..1])
        );
        assert_eq!(type_fingerprint("t", &[]).len(), 64);
    }
}

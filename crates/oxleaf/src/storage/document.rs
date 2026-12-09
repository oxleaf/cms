//! The stored document: its envelope, canonical JSON, its canonical size and its content hash, and
//! what storage refuses to store.

use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

use super::StorageError;
use super::limits::MAX_ENVELOPE_BYTES;

/// Field handle to stored value: the same alias as [`crate::schema::Fields`].
pub type Fields = crate::schema::Fields;

/// The envelope format storage writes. Always 1 in the beta; callers never supply it.
pub const ENVELOPE_FORMAT: u32 = 1;

/// What content-model calls the document is `fields`; storage wraps it, with the slug it asks
/// for, in the envelope `{"format": 1, "slug": …, "fields": …}`. Storage stores `fields` as the
/// caller passed it, without interpreting, completing or pruning it; member order is not kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// The slug this document asks for.
    pub slug: String,
    /// The field values by field handle, stored as given.
    pub fields: Fields,
}

/// What a read asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// The working draft: what the admin, the CLI, MCP and previews read.
    Draft,
    /// The live version: what the site shows.
    Live,
}

/// What is stored, as a scan reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocKind {
    /// The working draft; every localization has exactly one.
    Draft,
    /// The live version; a localization has at most one.
    Live,
    /// The scheduled snapshot: the copy a scheduled publish makes live; at most one.
    Scheduled,
    /// A revision: a full copy kept in the history, any number of them.
    Revision,
}

#[allow(dead_code, reason = "the storage primitives and reads use them")]
impl Variant {
    /// The stored form of the `variant` column: `draft` or `live`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Variant::Draft => "draft",
            Variant::Live => "live",
        }
    }
}

#[allow(dead_code, reason = "the storage primitives and reads use them")]
impl DocKind {
    /// The stored form in `oxleaf_documents.variant`: `draft`, `live` or `scheduled`; `None` for
    /// a revision, which lives in `oxleaf_revisions`.
    pub(crate) const fn variant(self) -> Option<&'static str> {
        match self {
            DocKind::Draft => Some("draft"),
            DocKind::Live => Some("live"),
            DocKind::Scheduled => Some("scheduled"),
            DocKind::Revision => None,
        }
    }
}

/// A document ready to be written: its envelope as canonical JSON, the envelope's size in bytes
/// and the content hash.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code, reason = "the storage primitives use it")]
pub(crate) struct Prepared {
    /// The canonical JSON of the envelope: the `body` column.
    pub(crate) envelope: String,
    /// `envelope.len()`: the `bytes` column.
    pub(crate) bytes: usize,
    /// The lowercase hexadecimal SHA-256 of the canonical `{"fields": …, "slug": …}`.
    pub(crate) hash: String,
}

#[allow(dead_code, reason = "the storage primitives and reads use them")]
impl Document {
    /// Checks that the document can be stored and prepares it: U+0000 anywhere is
    /// `InvalidDocument`; an envelope above 1,048,576 bytes is `DocumentTooLarge`.
    pub(crate) fn prepare(&self) -> Result<Prepared, StorageError> {
        if self.slug.contains('\0') || map_has_nul(&self.fields) {
            return Err(nul_error());
        }
        let mut fields = String::new();
        write_map(&self.fields, &mut fields);
        let slug = json_string(&self.slug);

        let envelope = format!(r#"{{"fields":{fields},"format":{ENVELOPE_FORMAT},"slug":{slug}}}"#);
        if envelope.len() > MAX_ENVELOPE_BYTES {
            return Err(StorageError::DocumentTooLarge {
                bytes: envelope.len(),
                max: MAX_ENVELOPE_BYTES,
            });
        }
        let hash = sha256_hex(format!(r#"{{"fields":{fields},"slug":{slug}}}"#).as_bytes());
        Ok(Prepared {
            bytes: envelope.len(),
            envelope,
            hash,
        })
    }

    /// The content hash, for a document that may not be storable.
    pub(crate) fn hash(&self) -> String {
        let mut fields = String::new();
        write_map(&self.fields, &mut fields);
        let slug = json_string(&self.slug);
        sha256_hex(format!(r#"{{"fields":{fields},"slug":{slug}}}"#).as_bytes())
    }

    /// Reads a stored envelope from its text. One that is not JSON is `StorageError::Database`;
    /// otherwise as [`Document::from_value`].
    pub(crate) fn from_envelope(text: &str) -> Result<Document, StorageError> {
        let value: Value = serde_json::from_str(text).map_err(|_| StorageError::Database {
            message: "a stored document envelope is not JSON".to_owned(),
        })?;
        Document::from_value(value)
    }

    /// Reads a stored envelope, as a `json` column decodes. One whose `format` is not 1, or that is
    /// not an object with a string `slug` and an object `fields`, is `StorageError::Database`.
    pub(crate) fn from_value(value: Value) -> Result<Document, StorageError> {
        let unreadable = |why: &str| StorageError::Database {
            message: format!("a stored document envelope {why}"),
        };
        let Value::Object(mut envelope) = value else {
            return Err(unreadable("is not an object"));
        };
        if envelope.get("format").and_then(Value::as_u64) != Some(u64::from(ENVELOPE_FORMAT)) {
            return Err(unreadable("has another format than 1"));
        }
        let Some(Value::String(slug)) = envelope.remove("slug") else {
            return Err(unreadable("has no slug"));
        };
        let Some(Value::Object(mut fields)) = envelope.remove("fields") else {
            return Err(unreadable("has no fields object"));
        };
        fields.values_mut().for_each(normalize_numbers);
        Ok(Document { slug, fields })
    }
}

/// `InvalidDocument` for a text that contains U+0000: a slug or a title.
#[allow(dead_code, reason = "the storage primitives use it")]
pub(crate) fn reject_nul(text: &str) -> Result<(), StorageError> {
    if text.contains('\0') {
        Err(nul_error())
    } else {
        Ok(())
    }
}

fn nul_error() -> StorageError {
    StorageError::InvalidDocument {
        reason: "it contains the character U+0000, which Postgres cannot store".to_owned(),
    }
}

fn map_has_nul(map: &Map<String, Value>) -> bool {
    map.iter()
        .any(|(key, value)| key.contains('\0') || value_has_nul(value))
}

fn value_has_nul(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains('\0'),
        Value::Array(items) => items.iter().any(value_has_nul),
        Value::Object(map) => map_has_nul(map),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// The lowercase hexadecimal SHA-256 of bytes.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        hex.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    hex
}

/// The canonical JSON of a value: UTF-8 without white space outside strings; object members sorted
/// by key in code point order at every depth, by an explicit sort (the workspace builds
/// `serde_json` with `preserve_order`, so a map keeps insertion order); strings, numbers, booleans
/// and `null` exactly as `serde_json` writes them; arrays in their order.
#[allow(dead_code, reason = "storage fingerprints and the parity dump use it")]
pub(crate) fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => write_map(map, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::String(text) => out.push_str(&json_string(text)),
        Value::Number(number) => out.push_str(&number_text(number)),
        Value::Null | Value::Bool(_) => out.push_str(&value.to_string()),
    }
}

/// A number in its canonical form, as `serde_json` writes the value it reads: an integer that fits
/// 64 bits without a fraction, any other number in the shortest form that reads back to the same
/// `f64`. The form is computed here rather than taken from the `Number`, so it holds whether or not
/// a dependency builds `serde_json` with `arbitrary_precision`, under which a `Number` keeps the
/// text it was parsed from (`1e21` reads as `1e+21`, and Postgres hands `jsonb` back as
/// `1000000000000000000000`). Laravel Rust switched that feature on until 0.2.0.
fn number_text(number: &Number) -> String {
    if let Some(whole) = number.as_u64() {
        return whole.to_string();
    }
    if let Some(whole) = number.as_i64() {
        return whole.to_string();
    }
    match number.as_f64() {
        Some(float) if float.is_finite() => {
            serde_json::to_string(&float).unwrap_or_else(|_| number.to_string())
        }
        _ => number.to_string(),
    }
}

/// Gives every number of a stored value its canonical form, so a value reads back the same from
/// both databases: Postgres keeps `jsonb` numbers as decimals and writes them without an exponent,
/// SQLite keeps the canonical text.
pub(crate) fn normalize_numbers(value: &mut Value) {
    match value {
        Value::Number(number) => {
            if let Ok(normal) = serde_json::from_str::<Number>(&number_text(number)) {
                *number = normal;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalize_numbers),
        Value::Object(map) => map.values_mut().for_each(normalize_numbers),
        Value::Null | Value::Bool(_) | Value::String(_) => {}
    }
}

fn write_map(map: &Map<String, Value>, out: &mut String) {
    let mut members: Vec<(&String, &Value)> = map.iter().collect();
    // `str`'s order compares UTF-8 bytes, which is code point order.
    members.sort_unstable_by(|a, b| a.0.cmp(b.0));
    out.push('{');
    for (index, (key, value)) in members.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&json_string(key));
        out.push(':');
        write_value(value, out);
    }
    out.push('}');
}

/// A JSON string exactly as `serde_json` writes it.
fn json_string(text: &str) -> String {
    Value::from(text).to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn document(slug: &str, fields: Value) -> Document {
        let Value::Object(fields) = fields else {
            panic!("fields must be an object")
        };
        Document {
            slug: slug.to_owned(),
            fields,
        }
    }

    #[test]
    fn the_hash_of_the_example_of_4_3() {
        let prepared = document("t", json!({ "title": "T" }))
            .prepare()
            .expect("storable");

        assert_eq!(
            prepared.hash,
            "79a9a13a1ba10c196ee4713c3adbda01ee22de70e6dc1c7efbb9270cc6715268"
        );
        assert_eq!(
            prepared.envelope,
            r#"{"fields":{"title":"T"},"format":1,"slug":"t"}"#
        );
        assert_eq!(prepared.bytes, 46);
    }

    #[test]
    fn member_order_changes_nothing() {
        let a = document("x", json!({ "b": 1, "a": { "d": [true, null], "c": "é" } }));
        let b = document("x", json!({ "a": { "c": "é", "d": [true, null] }, "b": 1 }));

        assert_eq!(a.hash(), b.hash());
        assert_eq!(
            canonical_json(&Value::Object(a.fields.clone())),
            r#"{"a":{"c":"é","d":[true,null]},"b":1}"#
        );
    }

    #[test]
    fn keys_sort_by_code_point() {
        let value = json!({ "é": 1, "z": 2, "A": 3, "_": 4, "10": 5, "9": 6 });

        assert_eq!(
            canonical_json(&value),
            r#"{"10":5,"9":6,"A":3,"_":4,"z":2,"é":1}"#
        );
    }

    #[test]
    fn numbers_are_written_as_serde_json_writes_them() {
        let value: Value =
            serde_json::from_str("[1,1.0,1e21,-0.5,9007199254740993,0.30000000000000004]")
                .expect("JSON");

        assert_eq!(
            canonical_json(&value),
            "[1,1.0,1e+21,-0.5,9007199254740993,0.30000000000000004]"
        );
        // A lexeme that is not serde_json's own form takes it: what serde_json writes for the
        // `f64` or the 64-bit integer the text stands for.
        let other: Value =
            serde_json::from_str("[1.50,1E2,-3,18446744073709551616,1000000000000000000000]")
                .expect("JSON");
        let float = |value: f64| serde_json::to_string(&value).expect("a float");
        assert_eq!(
            canonical_json(&other),
            format!(
                "[{},{},-3,{},1e+21]",
                float(1.5),
                float(100.0),
                float(18_446_744_073_709_551_616.0)
            )
        );
        assert_eq!(float(1.5), "1.5");
    }

    #[test]
    fn a_number_reads_back_the_same_from_either_database() {
        // What SQLite keeps (the canonical text) and what Postgres gives back for `jsonb`.
        let sqlite = r#"{"fields":{"z":[1,1.0,1e21,-0.5,9007199254740993]},"format":1,"slug":"a"}"#;
        let postgres = r#"{"slug": "a", "fields": {"z": [1, 1.0, 1000000000000000000000, -0.5, 9007199254740993]}, "format": 1}"#;
        let written = document(
            "a",
            serde_json::from_str(r#"{"z":[1,1.0,1e21,-0.5,9007199254740993]}"#).expect("JSON"),
        );

        assert_eq!(Document::from_envelope(sqlite), Ok(written.clone()));
        assert_eq!(Document::from_envelope(postgres), Ok(written.clone()));
        assert_eq!(
            Document::from_envelope(postgres).map(|read| read.hash()),
            Ok(written.hash())
        );
    }

    #[test]
    fn u0000_is_refused_anywhere() {
        let refused = |document: Document| {
            matches!(
                document.prepare(),
                Err(StorageError::InvalidDocument { .. })
            )
        };

        assert!(refused(document("a\0", json!({}))));
        assert!(refused(document("a", json!({ "note": "x\u{0}y" }))));
        assert!(refused(document(
            "a",
            json!({ "list": [{ "deep": ["\u{0}"] }] })
        )));
        assert!(refused(document("a", json!({ "k\u{0}": 1 }))));
        assert!(reject_nul("title\0").is_err());
        assert!(reject_nul("title").is_ok());
    }

    #[test]
    fn the_envelope_may_be_exactly_1_mib() {
        // `{"fields":{"note":"…"},"format":1,"slug":"s"}` is 44 bytes besides the note.
        let fits = document("s", json!({ "note": "a".repeat(MAX_ENVELOPE_BYTES - 44) }));
        let over = document("s", json!({ "note": "a".repeat(MAX_ENVELOPE_BYTES - 43) }));

        assert_eq!(fits.prepare().map(|p| p.bytes), Ok(MAX_ENVELOPE_BYTES));
        assert_eq!(
            over.prepare(),
            Err(StorageError::DocumentTooLarge {
                bytes: MAX_ENVELOPE_BYTES + 1,
                max: MAX_ENVELOPE_BYTES
            })
        );
    }

    #[test]
    fn an_envelope_reads_back() {
        let written = document(
            "charlie",
            json!({ "title": "Charlie", "legacy_x": { "b": 1, "a": [true, null] } }),
        );
        let prepared = written.prepare().expect("storable");

        assert_eq!(Document::from_envelope(&prepared.envelope), Ok(written));
        assert!(matches!(
            Document::from_envelope(r#"{"format":2,"slug":"a","fields":{}}"#),
            Err(StorageError::Database { .. })
        ));
        assert!(matches!(
            Document::from_envelope(r#"{"format":1,"slug":"a","fields":[]}"#),
            Err(StorageError::Database { .. })
        ));
    }
}

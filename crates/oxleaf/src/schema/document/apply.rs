//! Writing a document: `apply`, and the checks of a stored document, `problems` and
//! `publish_problems`.
//!
//! One walk serves all three. It normalizes every input value to the canonical stored value of its
//! field type and reports the problems of the tiers it was asked for, in document order: fields in
//! the description's order, a field's own problems before those of its nested values, and for one
//! value its save-tier problems before its publish-tier problems. `apply` walks the input at the
//! save tier; `problems` walks the read form of a stored document as if it were input, at both
//! tiers; `publish_problems` walks the read form at the publish tier only.
//!
//! The rules of one value outside rich text: a value of the wrong JSON type gets only the key its
//! field type names for it (`validation.type`, or the "anything else" key of number, date/time and
//! select); otherwise every save-tier rule that fails is reported once, in the order each field
//! type documents its rules, and the string rule comes last.

use std::collections::HashMap;
use std::io;

use serde_json::{Map, Value};
use uuid::Uuid;

use super::collections::Items;
use super::{Applied, ApplyError, AssetFacts, LeafFacts, RefLookup};
use crate::id::{AssetId, LeafId};
use crate::schema::description::{ContentTypeDef, FieldDef, FieldKind};
use crate::schema::messages::{
    DOCUMENT_TOO_LARGE, MIN_CHOICES, MIN_ITEMS, REQUIRED, TYPE, UNKNOWN_FIELD,
};
use crate::schema::path::FieldPath;
use crate::schema::problem::{Problem, Tier};
use crate::schema::rich_text::has_content;
use crate::schema::{Fields, SchemaDescription, SchemaError};

/// The largest compact UTF-8 JSON serialization of a stored document, in bytes.
pub(crate) const MAX_DOCUMENT_BYTES: usize = 1_048_576;

impl SchemaDescription {
    /// Merges `input` into `stored` (a new document when `None`) and checks the save tier. `input`
    /// is a patch of top-level fields: a field it names is normalized to the canonical stored value
    /// of its type, a field it does not name keeps its stored value untouched and unchecked, or
    /// gets its default when the document has none. Keys of `stored` that the description does not
    /// know stay in the document. `refs` is used only to check the type of a reference's target.
    ///
    /// Deterministic except for the identifiers of new blocks and list items, and idempotent:
    /// applying the read form of its own result changes nothing and returns an empty `changed`.
    ///
    /// # Errors
    ///
    /// [`ApplyError::Schema`] for a content type the description does not know;
    /// [`ApplyError::Invalid`] with every save-tier problem, in document order, when there is at
    /// least one (nothing is to be stored then).
    pub fn apply(
        &self,
        content_type: &str,
        stored: Option<&Fields>,
        input: &Fields,
        refs: &dyn RefLookup,
    ) -> Result<Applied, ApplyError> {
        let def = self.known(content_type)?;
        let mut check = Check::new(self, refs, Tiers::SAVE);
        let document = check.document(def, stored, input);
        if !check.problems.is_empty() {
            return Err(ApplyError::Invalid(check.problems));
        }

        // The fields the input set whose value now differs from the read form of the stored one.
        // Both sides are compared in their read forms, so the unknown keys that a stored embedded
        // struct, block or list item keeps do not count as a change.
        let changed = def
            .fields
            .iter()
            .filter(|field| input.contains_key(&field.handle))
            .filter(|field| {
                stored.is_none_or(|stored| {
                    self.read_field(field, document.get(&field.handle))
                        != self.read_field(field, stored.get(&field.handle))
                })
            })
            .map(|field| field.handle.clone())
            .collect();
        Ok(Applied { document, changed })
    }

    /// The publish-tier problems of a stored document (required fields that are empty, minimum
    /// counts), found on its read form, in document order.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn publish_problems(
        &self,
        content_type: &str,
        document: &Fields,
    ) -> Result<Vec<Problem>, SchemaError> {
        let def = self.known(content_type)?;
        let read = self.read_fields(&def.fields, document);
        let mut check = Check::new(self, &KnowsNothing, Tiers::PUBLISH);
        check.fields(&def.fields, Map::new(), &read, &FieldPath::root());
        Ok(check.problems)
    }

    /// The problems of both tiers of a stored document: its read form is applied to it as if it
    /// were input, so every field is checked by the rules of a write, and the publish tier is
    /// checked too. In document order; for one value its save-tier problems come first.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnknownContentType`] for a content type the description does not know.
    pub fn problems(
        &self,
        content_type: &str,
        document: &Fields,
        refs: &dyn RefLookup,
    ) -> Result<Vec<Problem>, SchemaError> {
        let def = self.known(content_type)?;
        let read = self.read_fields(&def.fields, document);
        let mut check = Check::new(self, refs, Tiers::BOTH);
        check.document(def, Some(document), &read);
        Ok(check.problems)
    }

    /// The problems of both tiers of a document taken as the input of a new write: every field is
    /// normalized as `apply` normalizes it, so a value that the read form would replace with its
    /// default (a fraction in an integer field) is still reported. In document order. The admin
    /// validates its form values the same way in the browser, so its vectors use this.
    #[cfg(feature = "testing")]
    pub(crate) fn input_problems(
        &self,
        content_type: &str,
        input: &Fields,
        refs: &dyn RefLookup,
    ) -> Result<Vec<Problem>, SchemaError> {
        let def = self.known(content_type)?;
        let mut check = Check::new(self, refs, Tiers::BOTH);
        check.document(def, None, input);
        Ok(check.problems)
    }
}

/// The tiers a walk reports.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Tiers {
    save: bool,
    publish: bool,
}

impl Tiers {
    /// `apply`.
    pub(crate) const SAVE: Tiers = Tiers {
        save: true,
        publish: false,
    };
    /// `publish_problems`.
    pub(crate) const PUBLISH: Tiers = Tiers {
        save: false,
        publish: true,
    };
    /// `problems`.
    pub(crate) const BOTH: Tiers = Tiers {
        save: true,
        publish: true,
    };
}

/// A lookup that knows no target: the publish tier never needs one.
struct KnowsNothing;

impl RefLookup for KnowsNothing {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        None
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

/// One walk over a document's input: the normalized values it builds and the problems it finds.
///
/// Each field kind has a normalizer, `fn(&mut Check, …, input, path) -> Option<Value>`: it returns
/// the canonical stored value, or `None` when the input does not have the shape of the field type
/// at all, and reports the save-tier problems of the value through [`Check::report`]. A value can
/// have a canonical shape and still break a rule (a text that is too long): the normalizer then
/// returns it and reports the problem, so the publish tier sees the value.
pub(crate) struct Check<'a> {
    pub(crate) description: &'a SchemaDescription,
    /// What the write knows about the targets of references.
    pub(crate) refs: &'a dyn RefLookup,
    tiers: Tiers,
    /// In the order found, which is document order.
    pub(crate) problems: Vec<Problem>,
    /// The number of blocks and list fields on the path to the value being checked.
    pub(crate) depth: usize,
    /// The identifiers of the blocks and list items met so far, in document order, each with
    /// whether one of them is in a field the input set.
    pub(crate) uids: HashMap<Uuid, bool>,
    /// The unknown keys of the stored blocks and list items of the top-level field being written,
    /// by identifier.
    pub(crate) carry: HashMap<Uuid, Map<String, Value>>,
}

impl<'a> Check<'a> {
    pub(crate) fn new(
        description: &'a SchemaDescription,
        refs: &'a dyn RefLookup,
        tiers: Tiers,
    ) -> Check<'a> {
        Check {
            description,
            refs,
            tiers,
            problems: Vec::new(),
            depth: 0,
            uids: HashMap::new(),
            carry: HashMap::new(),
        }
    }

    /// Keeps the problem when the walk reports its tier.
    pub(crate) fn report(&mut self, problem: Problem) {
        let wanted = match problem.tier {
            Tier::Save => self.tiers.save,
            Tier::Publish => self.tiers.publish,
        };
        if wanted {
            self.problems.push(problem);
        }
    }

    /// A save-tier problem without arguments at `path`.
    pub(crate) fn invalid(&mut self, path: &FieldPath, key: &str) {
        self.report(Problem::new(path.clone(), key, Tier::Save));
    }

    /// The input rules for a whole document: the merged document. The unknown keys and the
    /// identifiers of blocks and list items belong to the collections (`collections.rs`); duplicate
    /// identifiers are checked while the fields are walked, so their problems come in document
    /// order too.
    fn document(
        &mut self,
        def: &ContentTypeDef,
        stored: Option<&Fields>,
        input: &Fields,
    ) -> Fields {
        let base = stored.cloned().unwrap_or_default();
        let document = self.fields(&def.fields, base, input, &FieldPath::root());

        if !fits(&document) {
            let mut problem = Problem::new(FieldPath::root(), DOCUMENT_TOO_LARGE, Tier::Save);
            problem
                .args
                .insert("max_bytes".to_owned(), Value::from(MAX_DOCUMENT_BYTES));
            self.report(problem);
        }
        document
    }

    /// Merges `input` into `base` for the object that holds `fields`: a document, an embedded
    /// struct, or the fields of a block or list item. `path` is the object's path.
    ///
    /// A key of `input` that is not one of `fields` is `validation.unknownField` at
    /// `<path>.<key>`. Each field that `input` has is normalized and set; a field it does not
    /// have keeps the value of `base`, or gets its default when `base` has none. Keys of `base`
    /// that are not fields stay as they are. The result keeps the key order of `base`, with new
    /// keys after it in the order of `fields`.
    pub(crate) fn fields(
        &mut self,
        fields: &[FieldDef],
        base: Map<String, Value>,
        input: &Map<String, Value>,
        path: &FieldPath,
    ) -> Map<String, Value> {
        self.merge(fields, base, input, path, &[])
    }

    /// [`fields`](Self::fields) for an object whose `reserved` keys are not field handles and
    /// are not unknown either (`_uid` and `_type` of a block). They are never taken from `input`:
    /// `base` holds them.
    ///
    /// At the top level of a document (the empty `path`) it also prepares the rules that look
    /// across a top-level field: the unknown keys of its stored blocks and list items, which the
    /// items of the input carry over, and the identifiers of the items of a field the input does
    /// not set, which take part in the duplicate check.
    pub(crate) fn merge(
        &mut self,
        fields: &[FieldDef],
        base: Map<String, Value>,
        input: &Map<String, Value>,
        path: &FieldPath,
        reserved: &[&str],
    ) -> Map<String, Value> {
        for key in input.keys() {
            if !reserved.contains(&key.as_str()) && !fields.iter().any(|field| field.handle == *key)
            {
                self.invalid(&path.child(key), UNKNOWN_FIELD);
            }
        }

        let top = path.is_root();
        let mut object = base;
        for field in fields {
            let field_path = path.child(&field.handle);
            if let Some(value) = input.get(&field.handle) {
                if top {
                    self.carry = match object.get(&field.handle) {
                        Some(stored) => self.carried(field, stored),
                        None => HashMap::new(),
                    };
                }
                let value = self.field(field, value, object.get(&field.handle), &field_path);
                if top {
                    self.carry.clear();
                }
                object.insert(field.handle.clone(), value);
            } else if let Some(stored) = object.get(&field.handle) {
                if top {
                    self.kept(field, stored, &field_path);
                }
            } else {
                object.insert(field.handle.clone(), field.default.clone());
            }
        }
        object
    }

    /// The value to store for the input value of one field: its canonical stored value, or the
    /// input itself when it does not have the field type's shape (the write is refused then).
    /// `stored` is the field's value in the object the input is merged into.
    pub(crate) fn field(
        &mut self,
        field: &FieldDef,
        input: &Value,
        stored: Option<&Value>,
        path: &FieldPath,
    ) -> Value {
        let normalized = match &field.kind {
            FieldKind::Text { multiline, max, .. } => self.text(*multiline, *max, input, path),
            FieldKind::Number {
                integer,
                min,
                max,
                nullable,
            } => self.number(*integer, *min, *max, *nullable, input, path),
            FieldKind::Boolean => self.boolean(input, path),
            FieldKind::DateTime { precision } => self.date_time(*precision, input, path),
            FieldKind::Email => self.email(input, path),
            FieldKind::Select { options, nullable } => self.select(options, *nullable, input, path),
            FieldKind::MultiSelect { options, max, .. } => {
                self.multi_select(options, *max, input, path)
            }
            FieldKind::Relation {
                to, multiple, max, ..
            } => self.relation(to, *multiple, *max, input, path),
            FieldKind::Asset {
                accept,
                multiple,
                max,
                ..
            } => self.asset(accept, *multiple, *max, input, path),
            FieldKind::Link { link_types } => self.link(link_types, input, path),
            FieldKind::Embed => self.embed(input, path),
            // A container reports the problems of its nested values itself, after its own.
            FieldKind::Struct { group } => return self.embedded(group, input, stored, path),
            FieldKind::Blocks {
                blocks, min, max, ..
            } => return self.collection(field, Items::Blocks(blocks), *min, *max, input, path),
            FieldKind::List {
                group, min, max, ..
            } => {
                return self.collection(field, Items::List(group), *min, *max, input, path);
            }
            FieldKind::RichText(profile) => self.rich_text(profile, input, path),
        };
        match normalized {
            Some(value) => {
                self.publish_rules(field, &value, path);
                value
            }
            None => input.clone(),
        }
    }

    /// An embedded struct: its input object is handled like the top level of a document, merged
    /// into the stored object; `null` sets every field of the group to its default. Keys of the
    /// stored object that the group does not know stay, as at the top level.
    fn embedded(
        &mut self,
        group: &str,
        input: &Value,
        stored: Option<&Value>,
        path: &FieldPath,
    ) -> Value {
        let fields = self.description.group_fields(group);
        let mut base = stored
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        match input {
            Value::Object(input) => Value::Object(self.fields(fields, base, input, path)),
            Value::Null => {
                for field in fields {
                    base.insert(field.handle.clone(), field.default.clone());
                }
                Value::Object(base)
            }
            _ => {
                self.invalid(path, TYPE);
                input.clone()
            }
        }
    }

    /// The publish-tier rules of a field's own value (not those of its nested values), on its
    /// canonical stored value: `required` and empty, and the minimum of a multi-select
    /// (`validation.minChoices`), a multiple relation (`validation.minChoices`) and a multiple
    /// asset field (`validation.minItems`). For a collection, empty means zero items, and when
    /// `required` and the minimum would both report, only `validation.required` is reported. Blocks
    /// and lists check their own (`collections.rs`), as containers do.
    pub(crate) fn publish_rules(&mut self, field: &FieldDef, value: &Value, path: &FieldPath) {
        if !self.tiers.publish {
            return;
        }
        let count = value.as_array().map_or(0, Vec::len);
        match &field.kind {
            // `required` is not allowed on these.
            FieldKind::Boolean | FieldKind::Struct { .. } => {}
            FieldKind::MultiSelect { min, .. }
            | FieldKind::Relation {
                multiple: true,
                min,
                ..
            } => self.minimum(field, count, *min, MIN_CHOICES, path),
            FieldKind::Asset {
                multiple: true,
                min,
                ..
            } => self.minimum(field, count, *min, MIN_ITEMS, path),
            kind => {
                if field.required && is_empty(kind, value) {
                    self.report(Problem::new(path.clone(), REQUIRED, Tier::Publish));
                }
            }
        }
    }

    /// The publish-tier count rules of a collection with `count` items: `validation.required`
    /// when it is `required` and empty, else `key` with `{ min }` when it has fewer items than
    /// `min`.
    pub(crate) fn minimum(
        &mut self,
        field: &FieldDef,
        count: usize,
        min: Option<u32>,
        key: &str,
        path: &FieldPath,
    ) {
        if field.required && count == 0 {
            self.report(Problem::new(path.clone(), REQUIRED, Tier::Publish));
        } else if let Some(min) = min
            && count < min as usize
        {
            self.report(Problem::new(path.clone(), key, Tier::Publish).with("min", min));
        }
    }
}

/// Whether a canonical stored value is empty for the rule `required`: a text with no character
/// other than tab, line feed, carriage return and space; rich text without content; a collection
/// with zero items; `null`.
pub(crate) fn is_empty(kind: &FieldKind, value: &Value) -> bool {
    match (kind, value) {
        (FieldKind::Text { .. }, Value::String(text)) => {
            text.chars().all(|c| matches!(c, '\t' | '\n' | '\r' | ' '))
        }
        (FieldKind::RichText(_), value) => !has_content(value),
        (_, Value::Array(items)) => items.is_empty(),
        (_, value) => value.is_null(),
    }
}

/// The string rule: whether the text holds a character that no string in a document may hold
/// (U+0000 to U+0008, U+000B, U+000C, U+000E to U+001F, U+007F). Tab, line feed and carriage return
/// are not among them.
pub(crate) fn has_control_character(text: &str) -> bool {
    text.chars().any(is_control_character)
}

/// A character that the string rule forbids: U+0000 to U+0008, U+000B, U+000C, U+000E to U+001F,
/// U+007F.
pub(crate) fn is_control_character(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{7F}'
    )
}

/// Whether the document's compact UTF-8 JSON serialization is at most
/// [`MAX_DOCUMENT_BYTES`] long. Counts without building the text and stops at the limit.
fn fits(document: &Fields) -> bool {
    /// Counts the bytes written and fails once they pass the limit.
    struct Counter(usize);

    impl io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            if self.0 > MAX_DOCUMENT_BYTES {
                Err(io::Error::other("the document is too large"))
            } else {
                Ok(bytes.len())
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    // A JSON value always serializes; the only error is the counter's.
    serde_json::to_writer(&mut Counter(0), document).is_ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_string_rule_refuses_control_characters_but_tab_line_feed_and_carriage_return() {
        for allowed in ["", "plain", "tab\there", "a\nb\r\nc", "\u{80}\u{A0}é😀"] {
            assert!(!has_control_character(allowed), "{allowed:?}");
        }
        for refused in [
            "\u{0}", "a\u{1}", "\u{8}", "\u{B}", "\u{C}", "\u{E}", "\u{1F}", "\u{7F}",
        ] {
            assert!(has_control_character(refused), "{refused:?}");
        }
    }

    #[test]
    fn the_size_limit_is_on_the_compact_serialization() {
        // `{"a":"…"}` is 8 bytes around the text.
        let document = |length: usize| match json!({ "a": "x".repeat(length) }) {
            Value::Object(fields) => fields,
            _ => unreachable!(),
        };

        assert!(fits(&document(MAX_DOCUMENT_BYTES - 8)));
        assert!(!fits(&document(MAX_DOCUMENT_BYTES - 7)));
        // Multi-byte characters count by their UTF-8 bytes.
        let wide = match json!({ "a": "é".repeat((MAX_DOCUMENT_BYTES - 8) / 2) }) {
            Value::Object(fields) => fields,
            _ => unreachable!(),
        };
        assert!(fits(&wide));
    }
}

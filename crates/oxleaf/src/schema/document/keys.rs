//! Indexed and shared keys (docs/spec/content-model.md 5.7).

use serde_json::Value;

use super::FieldKey;
use crate::schema::description::{FieldDef, FieldKind};
use crate::schema::{Fields, SchemaDescription};

impl SchemaDescription {
    /// The `#[indexed]` fields of a content type with their keys, depth-first in the
    /// description's order, through embedded structs only. Empty for an unknown content type.
    #[must_use]
    pub fn indexed_keys(&self, content_type: &str) -> Vec<FieldKey<'_>> {
        self.keys(content_type, |field| field.indexed)
    }

    /// The `#[shared]` fields of a content type with their keys, in the same order as
    /// [`indexed_keys`](Self::indexed_keys). Empty for an unknown content type.
    #[must_use]
    pub fn shared_keys(&self, content_type: &str) -> Vec<FieldKey<'_>> {
        self.keys(content_type, |field| field.shared)
    }

    /// The value at a key (`seo.no_index`) in a document, its read form or a stored document;
    /// `None` when a part of the path is missing.
    #[must_use]
    pub fn value_at<'a>(&self, document: &'a Fields, key: &str) -> Option<&'a Value> {
        let mut segments = key.split('.');
        let mut value = document.get(segments.next()?)?;
        for segment in segments {
            value = value.as_object()?.get(segment)?;
        }
        Some(value)
    }

    fn keys(&self, content_type: &str, pick: fn(&FieldDef) -> bool) -> Vec<FieldKey<'_>> {
        let mut keys = Vec::new();
        if let Some(def) = self.content_type(content_type) {
            self.collect_keys(&def.fields, None, pick, &mut Vec::new(), &mut keys);
        }
        keys
    }

    /// Depth-first through embedded structs. `groups` holds the field groups on the way down: a
    /// group that embeds itself (possible only in a loaded description) is not entered twice.
    fn collect_keys<'a>(
        &'a self,
        fields: &'a [FieldDef],
        prefix: Option<&str>,
        pick: fn(&FieldDef) -> bool,
        groups: &mut Vec<&'a str>,
        keys: &mut Vec<FieldKey<'a>>,
    ) {
        for field in fields {
            let key = match prefix {
                Some(prefix) => format!("{prefix}.{}", field.handle),
                None => field.handle.clone(),
            };
            if pick(field) {
                keys.push(FieldKey {
                    key: key.clone(),
                    field,
                });
            }
            if let FieldKind::Struct { group } = &field.kind
                && !groups.contains(&group.as_str())
                && let Some(def) = self.group(group)
            {
                groups.push(group);
                self.collect_keys(&def.fields, Some(&key), pick, groups, keys);
                groups.pop();
            }
        }
    }
}

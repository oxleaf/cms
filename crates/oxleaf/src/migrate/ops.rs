//! Helpers for the closures of a [`MigrationPlan`](super::MigrationPlan): small edits of the
//! fields of a document or a block.
//!
//! ```ignore
//! plan.content_type("post", |fields, _| {
//!     ops::rename_field(fields, "summary", "intro");
//!     ops::set_if_missing(fields, "summary", serde_json::json!(""));
//!     Ok(())
//! });
//! ```

use serde_json::Value;

use crate::schema::Fields;

/// Moves the value of `from` to `to`. No effect when `from` is missing; overwrites `to`.
pub fn rename_field(fields: &mut Fields, from: &str, to: &str) {
    if let Some(value) = fields.shift_remove(from) {
        fields.insert(to.to_owned(), value);
    }
}

/// Removes `name` and returns its value, or `None` when it is missing.
pub fn remove_field(fields: &mut Fields, name: &str) -> Option<Value> {
    fields.shift_remove(name)
}

/// Sets `name` to `value` when the key is missing; a key that holds any value, `null` included,
/// stays as it is.
pub fn set_if_missing(fields: &mut Fields, name: &str, value: Value) {
    fields.entry(name).or_insert(value);
}

/// Replaces the value of `name` with what `f` makes of it. No effect when `name` is missing.
pub fn map_field(fields: &mut Fields, name: &str, f: impl FnOnce(Value) -> Value) {
    if let Some(slot) = fields.get_mut(name) {
        let value = std::mem::take(slot);
        *slot = f(value);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fields(value: Value) -> Fields {
        match value {
            Value::Object(fields) => fields,
            other => panic!("not an object: {other}"),
        }
    }

    #[test]
    fn rename_field_moves_a_value_and_overwrites_the_target() {
        let mut doc = fields(json!({ "summary": "A", "intro": "old" }));

        rename_field(&mut doc, "summary", "intro");

        assert_eq!(Value::Object(doc), json!({ "intro": "A" }));
    }

    #[test]
    fn rename_field_of_a_missing_key_changes_nothing() {
        let mut doc = fields(json!({ "intro": "old" }));

        rename_field(&mut doc, "summary", "intro");
        rename_field(&mut doc, "intro", "intro");

        assert_eq!(Value::Object(doc), json!({ "intro": "old" }));
    }

    #[test]
    fn remove_field_returns_the_removed_value() {
        let mut doc = fields(json!({ "summary": "A", "title": "One" }));

        assert_eq!(remove_field(&mut doc, "summary"), Some(json!("A")));
        assert_eq!(remove_field(&mut doc, "summary"), None);
        assert_eq!(Value::Object(doc), json!({ "title": "One" }));
    }

    #[test]
    fn set_if_missing_keeps_a_present_value_even_when_it_is_null() {
        let mut doc = fields(json!({ "intro": null }));

        set_if_missing(&mut doc, "intro", json!("x"));
        set_if_missing(&mut doc, "summary", json!(""));

        assert_eq!(Value::Object(doc), json!({ "intro": null, "summary": "" }));
    }

    #[test]
    fn map_field_replaces_a_present_value_only() {
        let mut doc = fields(json!({ "quote": "loud" }));
        let upper = |value: Value| match value {
            Value::String(text) => Value::String(text.to_uppercase()),
            other => other,
        };

        map_field(&mut doc, "quote", upper);
        map_field(&mut doc, "author", |_| json!("never"));

        assert_eq!(Value::Object(doc), json!({ "quote": "LOUD" }));
    }
}

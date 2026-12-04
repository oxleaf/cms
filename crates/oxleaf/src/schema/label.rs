//! Labels per admin language and the humanized form of a handle (docs/spec/content-model.md 2.2).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The language every label has.
const ENGLISH: &str = "en";

/// A text per admin language. It always has an English text; other languages are present only
/// when declared, and the admin falls back to English for them.
///
/// In JSON a label is an object with one member per language, keys sorted:
/// `{ "en": "Title", "nl": "Titel" }`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Label {
    /// Language code to text; always holds `en`. Sorted, as the JSON form wants it.
    texts: BTreeMap<String, String>,
}

impl Label {
    /// A label with only an English text.
    pub fn new(en: impl Into<String>) -> Label {
        let mut texts = BTreeMap::new();
        texts.insert(ENGLISH.to_owned(), en.into());
        Label { texts }
    }

    /// The label with a text for one more language (two lowercase letters). A second text for the
    /// same language replaces the first; `with("en", …)` replaces the English text.
    #[must_use]
    pub fn with(mut self, language: &str, text: impl Into<String>) -> Label {
        self.texts.insert(language.to_owned(), text.into());
        self
    }

    /// The text for a language, or the English text when the label has none for it.
    #[must_use]
    pub fn get(&self, language: &str) -> &str {
        self.texts
            .get(language)
            .or_else(|| self.texts.get(ENGLISH))
            .map_or("", String::as_str)
    }

    /// The English text.
    #[must_use]
    pub fn en(&self) -> &str {
        self.get(ENGLISH)
    }

    /// The languages and their texts, sorted by language code.
    pub fn languages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.texts
            .iter()
            .map(|(language, text)| (language.as_str(), text.as_str()))
    }

    /// The JSON form: one member per language, keys sorted.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(
            self.texts
                .iter()
                .map(|(language, text)| (language.clone(), Value::String(text.clone())))
                .collect::<Map<String, Value>>(),
        )
    }

    /// Reads the JSON form strictly: an object of string members that has `en`.
    pub(crate) fn from_value(value: &Value) -> Result<Label, String> {
        let Some(object) = value.as_object() else {
            return Err("a label must be an object".to_owned());
        };
        let mut texts = BTreeMap::new();
        for (language, text) in object {
            if !is_language(language) {
                return Err(format!(
                    "the label key `{language}` is not two lowercase letters"
                ));
            }
            let Some(text) = text.as_str() else {
                return Err(format!("the label text for `{language}` must be a string"));
            };
            texts.insert(language.clone(), text.to_owned());
        }
        if !texts.contains_key(ENGLISH) {
            return Err("a label must have an `en` member".to_owned());
        }
        Ok(Label { texts })
    }
}

impl From<&str> for Label {
    /// An English-only label.
    fn from(en: &str) -> Label {
        Label::new(en)
    }
}

impl From<String> for Label {
    /// An English-only label.
    fn from(en: String) -> Label {
        Label::new(en)
    }
}

/// Whether a label key is a language code: two lowercase ASCII letters.
pub(crate) fn is_language(key: &str) -> bool {
    key.len() == 2 && key.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// The humanized form of a handle: every `_` and `-` becomes a space and the first character is
/// uppercased (`published_at` becomes "Published at", `menu-item` becomes "Menu item").
#[must_use]
pub fn humanize(handle: &str) -> String {
    let spaced = handle.replace(['_', '-'], " ");
    let mut characters = spaced.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_humanized() {
        assert_eq!(humanize("published_at"), "Published at");
        assert_eq!(humanize("menu-item"), "Menu item");
        assert_eq!(humanize("long-read"), "Long read");
        assert_eq!(humanize("kitchen"), "Kitchen");
        assert_eq!(humanize(""), "");
    }

    #[test]
    fn a_label_falls_back_to_english() {
        let label = Label::new("Title").with("nl", "Titel");

        assert_eq!(label.get("nl"), "Titel");
        assert_eq!(label.get("de"), "Title");
        assert_eq!(label.en(), "Title");
        assert_eq!(Label::from("Name").get("nl"), "Name");
    }

    #[test]
    fn the_json_form_has_its_keys_sorted() {
        let label = Label::new("Title").with("nl", "Titel").with("de", "Titel");

        assert_eq!(
            serde_json::to_string(&label.to_value()).expect("JSON"),
            r#"{"de":"Titel","en":"Title","nl":"Titel"}"#
        );
        assert_eq!(Label::from_value(&label.to_value()), Ok(label));
    }

    #[test]
    fn the_json_form_is_read_strictly() {
        for (json, problem) in [
            (r#""Title""#, "must be an object"),
            (r#"{"nl":"Titel"}"#, "must have an `en` member"),
            (
                r#"{"en":"Title","english":"x"}"#,
                "is not two lowercase letters",
            ),
            (r#"{"en":5}"#, "must be a string"),
        ] {
            let value: Value = serde_json::from_str(json).expect("JSON");
            let error = Label::from_value(&value).expect_err(json);
            assert!(error.contains(problem), "{json}: {error}");
        }
    }
}

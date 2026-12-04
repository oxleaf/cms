//! The input rules of the scalar field types (docs/spec/content-model.md 6.2, 6.4 to 6.7): text,
//! number, boolean, date/time, email, select and multi-select.
//!
//! Each normalizer returns the canonical stored value, the same shape `read` returns (so a write
//! of the read form changes nothing), or `None` when the input does not have the field type's
//! shape at all. It reports the save-tier problems of the value in the order its subsection lists
//! the rules, and the string rule of 5.4 last, for every string the value carries.

use std::borrow::Cow;

use serde_json::Value;

use super::apply::{Check, has_control_character};
use super::read;
use crate::schema::description::{OptionDef, Precision, bound};
use crate::schema::messages::{
    CONTROL_CHARACTER, DATE, DATE_TIME, EMAIL, INT, INT_MAX, INT_MIN, INT_RANGE, MAX_CHOICES,
    MAX_LENGTH, NUMBER, NUMBER_MAX, NUMBER_MIN, NUMBER_RANGE, OPTION, SINGLE_LINE, TYPE,
};
use crate::schema::path::FieldPath;
use crate::schema::problem::{Problem, Tier};
use crate::schema::values::Email;

impl Check<'_> {
    /// Text (6.2): a string, stored as given (not trimmed); in a multiline field `\r\n` and a
    /// lone `\r` become `\n`; `null` becomes `""`. Rules: a line break in a single-line field,
    /// more code points than `max`, the string rule.
    pub(crate) fn text(
        &mut self,
        multiline: bool,
        max: Option<u32>,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        let text = match input {
            Value::Null => return Some(Value::from("")),
            Value::String(text) => text.as_str(),
            _ => {
                self.invalid(path, TYPE);
                return None;
            }
        };
        let stored = if multiline {
            line_feeds(text)
        } else {
            Cow::Borrowed(text)
        };

        if !multiline && text.contains(['\n', '\r']) {
            self.invalid(path, SINGLE_LINE);
        }
        if let Some(max) = max
            && stored.chars().count() > max as usize
        {
            self.report(Problem::new(path.clone(), MAX_LENGTH, Tier::Save).with("max", max));
        }
        self.string_rule(&stored, path);
        Some(Value::from(stored.into_owned()))
    }

    /// Number (6.4): a JSON number; an integer field takes a number whose fractional part is zero
    /// (`5.0` is stored as `5`) inside the integer range; `null` when nullable. Any other input,
    /// and a value outside `min` to `max`, is exactly one problem, chosen by the declared bounds.
    pub(crate) fn number(
        &mut self,
        integer: bool,
        min: Option<f64>,
        max: Option<f64>,
        nullable: bool,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        if nullable && input.is_null() {
            return Some(Value::Null);
        }
        let within = |number: f64| {
            min.is_none_or(|min| number >= min) && max.is_none_or(|max| number <= max)
        };
        let value = if integer {
            // Inside the integer range an i64 converts to an f64 without loss.
            read::integer(input)
                .filter(|number| within(*number as f64))
                .map(Value::from)
        } else {
            read::decimal(input)
                .filter(|number| within(*number))
                .map(Value::from)
        };
        if value.is_none() {
            self.report(number_problem(integer, min, max, path));
        }
        value
    }

    /// Boolean (6.5): `true` or `false`; anything else, `null` included, is `validation.type`.
    pub(crate) fn boolean(&mut self, input: &Value, path: &FieldPath) -> Option<Value> {
        if input.is_boolean() {
            Some(input.clone())
        } else {
            self.invalid(path, TYPE);
            None
        }
    }

    /// Date/time (6.6, plan D9): precision `date-time` takes an RFC 3339 `date-time` and stores
    /// it in UTC with whole seconds; precision `date` takes `YYYY-MM-DD` of a date that exists;
    /// `null` is the empty value. Anything else is `validation.dateTime` or `validation.date`.
    pub(crate) fn date_time(
        &mut self,
        precision: Precision,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        let key = match precision {
            Precision::DateTime => DATE_TIME,
            Precision::Date => DATE,
        };
        let text = match input {
            Value::Null => return Some(Value::Null),
            Value::String(text) => text,
            _ => {
                self.invalid(path, key);
                return None;
            }
        };
        let stored = match precision {
            Precision::DateTime => read::parse_date_time(text).map(|t| read::format_date_time(&t)),
            Precision::Date => read::parse_date(text).map(|date| read::format_date(&date)),
        };
        if stored.is_none() {
            self.invalid(path, key);
        }
        self.string_rule(text, path);
        stored.map(Value::from)
    }

    /// Email (6.6): a string without its leading and trailing tabs, line breaks and spaces; `""`
    /// after trimming becomes `null`. Longer than 254 characters or not matching the pattern of
    /// 6.6: `validation.email`.
    pub(crate) fn email(&mut self, input: &Value, path: &FieldPath) -> Option<Value> {
        let text = match input {
            Value::Null => return Some(Value::Null),
            Value::String(text) => text,
            _ => {
                self.invalid(path, TYPE);
                return None;
            }
        };
        let stored = if read::trim_blank(text).is_empty() {
            Some(Value::Null)
        } else if let Ok(email) = Email::try_from(text.as_str()) {
            Some(Value::from(email.as_str()))
        } else {
            self.invalid(path, EMAIL);
            None
        };
        self.string_rule(text, path);
        stored
    }

    /// Select (6.7): a string equal to one of the option values; `null` when nullable. Anything
    /// else, `null` on a field that is not nullable included, is `validation.option`.
    pub(crate) fn select(
        &mut self,
        options: &[OptionDef],
        nullable: bool,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        if nullable && input.is_null() {
            return Some(Value::Null);
        }
        let stored = read::option(input, |text| {
            options.iter().find(|option| option.value == text)
        })
        .map(|option| Value::from(option.value.as_str()));
        if stored.is_none() {
            self.invalid(path, OPTION);
        }
        if let Value::String(text) = input {
            self.string_rule(text, path);
        }
        stored
    }

    /// Multi-select (6.7): an array of option values, stored without duplicates in the order the
    /// options are declared; `null` becomes `[]`. Rules: an element that is not an option value,
    /// more values than `max` (counted after duplicates are removed), the string rule.
    pub(crate) fn multi_select(
        &mut self,
        options: &[OptionDef],
        max: Option<u32>,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        let elements = match input {
            Value::Null => return Some(Value::Array(Vec::new())),
            Value::Array(elements) => elements,
            _ => {
                self.invalid(path, TYPE);
                return None;
            }
        };
        let positions: Vec<Option<usize>> = elements
            .iter()
            .map(|element| {
                element
                    .as_str()
                    .and_then(|text| options.iter().position(|option| option.value == text))
            })
            .collect();
        let mut chosen: Vec<usize> = positions.iter().flatten().copied().collect();
        chosen.sort_unstable();
        chosen.dedup();

        if positions.contains(&None) {
            self.invalid(path, OPTION);
        }
        if let Some(max) = max
            && chosen.len() > max as usize
        {
            self.report(Problem::new(path.clone(), MAX_CHOICES, Tier::Save).with("max", max));
        }
        if elements
            .iter()
            .filter_map(Value::as_str)
            .any(has_control_character)
        {
            self.invalid(path, CONTROL_CHARACTER);
        }
        Some(Value::Array(
            chosen
                .into_iter()
                .map(|index| Value::from(options[index].value.as_str()))
                .collect(),
        ))
    }

    /// The string rule of 5.4 for one string of a value: `validation.controlCharacter` at the
    /// field's path.
    pub(crate) fn string_rule(&mut self, text: &str, path: &FieldPath) {
        if has_control_character(text) {
            self.invalid(path, CONTROL_CHARACTER);
        }
    }
}

/// The text with `\r\n` and every lone `\r` turned into `\n`.
fn line_feeds(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The one problem of a number input that is refused (6.4), chosen by the declared bounds: with
/// both bounds the range key with `{ min, max }`, with one bound its key, with none the plain key;
/// `validation.int…` on an integer field, `validation.number…` on a decimal one. The bounds are
/// integers on an integer field and floats on a decimal one (plan D6).
fn number_problem(integer: bool, min: Option<f64>, max: Option<f64>, path: &FieldPath) -> Problem {
    let [range, at_least, at_most, plain] = if integer {
        [INT_RANGE, INT_MIN, INT_MAX, INT]
    } else {
        [NUMBER_RANGE, NUMBER_MIN, NUMBER_MAX, NUMBER]
    };
    let key = match (min, max) {
        (Some(_), Some(_)) => range,
        (Some(_), None) => at_least,
        (None, Some(_)) => at_most,
        (None, None) => plain,
    };
    let mut problem = Problem::new(path.clone(), key, Tier::Save);
    for (name, value) in [("min", min), ("max", max)] {
        if value.is_some() {
            problem.args.insert(name.to_owned(), bound(value, integer));
        }
    }
    problem
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_refused_number_is_one_problem_chosen_by_the_declared_bounds() {
        let problem = |integer: bool, min: Option<f64>, max: Option<f64>| {
            serde_json::to_value(number_problem(integer, min, max, &FieldPath::from("n")))
                .expect("serializable")
        };
        let expected = |key: &str, args: Value| json!({ "path": "n", "key": key, "args": args, "tier": "save" });

        assert_eq!(
            problem(true, Some(1.0), Some(60.0)),
            expected("validation.intRange", json!({ "min": 1, "max": 60 }))
        );
        assert_eq!(
            problem(true, Some(-5.0), None),
            expected("validation.intMin", json!({ "min": -5 }))
        );
        assert_eq!(
            problem(true, None, Some(9.0)),
            expected("validation.intMax", json!({ "max": 9 }))
        );
        assert_eq!(
            problem(true, None, None),
            expected("validation.int", json!({}))
        );
        assert_eq!(
            problem(false, Some(0.0), Some(1.0)),
            expected("validation.numberRange", json!({ "min": 0.0, "max": 1.0 }))
        );
        assert_eq!(
            problem(false, Some(0.5), None),
            expected("validation.numberMin", json!({ "min": 0.5 }))
        );
        assert_eq!(
            problem(false, None, Some(2.0)),
            expected("validation.numberMax", json!({ "max": 2.0 }))
        );
        assert_eq!(
            problem(false, None, None),
            expected("validation.number", json!({}))
        );
        // D6: the JSON values tell an integer from a float.
        assert_ne!(
            problem(false, Some(0.0), Some(1.0)),
            expected("validation.numberRange", json!({ "min": 0, "max": 1 }))
        );
    }

    #[test]
    fn line_endings_become_line_feeds() {
        assert_eq!(line_feeds("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(line_feeds("\r\r\n\n"), "\n\n\n");
        assert!(matches!(line_feeds("a\nb"), Cow::Borrowed("a\nb")));
    }
}

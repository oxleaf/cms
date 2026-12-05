//! Decoding a JSON input into the input struct of an action or a read (docs/spec/actions.md 5.2):
//! one `serde` pass, the shape check. A mismatch is `InvalidInput` with the first issue in
//! document order, a JSON Pointer (RFC 6901) to it and one of the codes `missing`,
//! `unknown_field`, `type`, `format`, `enum` and `range`.

use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_path_to_error::Segment;

use super::Error;

/// Decodes `input` into the input struct of `operation` (a wire name). `non_nullable` lists the
/// optional fields whose schema does not take `null` (5.1).
///
/// # Errors
///
/// `InvalidInput` with one issue: the input is not an object (`type`, pointer `""`), a field that
/// is never `null` holds `null` (`type`), or `serde` refuses the input.
pub(crate) fn decode<T: DeserializeOwned>(
    operation: &str,
    input: Value,
    non_nullable: &[String],
) -> Result<T, Error> {
    let Value::Object(object) = &input else {
        return Err(issue(
            "",
            "type",
            format!("The input of {operation} must be a JSON object."),
        ));
    };
    if let Some((key, _)) = object
        .iter()
        .find(|(key, value)| value.is_null() && non_nullable.contains(key))
    {
        return Err(issue(
            &pointer([key.as_str()]),
            "type",
            format!("The input field `{key}` of {operation} may be left out but is never null."),
        ));
    }
    serde_path_to_error::deserialize(input).map_err(|error| refused(operation, &error))
}

/// The issue of a refusal by `serde`, at the path where it happened.
fn refused(operation: &str, error: &serde_path_to_error::Error<serde_json::Error>) -> Error {
    let mut segments: Vec<String> = error
        .path()
        .iter()
        .filter_map(|segment| match segment {
            Segment::Map { key } => Some(key.clone()),
            Segment::Seq { index } => Some(index.to_string()),
            Segment::Enum { .. } | Segment::Unknown => None,
        })
        .collect();
    let text = error.inner().to_string();
    let (code, field) = classify(&text);
    if let Some(field) = field
        && segments.last() != Some(&field)
    {
        segments.push(field);
    }
    let at = pointer(segments.iter().map(String::as_str));
    let message = match (code, segments.last()) {
        ("missing", Some(field)) => format!("{operation} needs the input field `{field}`."),
        ("unknown_field", Some(field)) => format!("{operation} has no input field `{field}`."),
        _ => format!("{}.", capitalized(&text)),
    };
    issue(&at, code, message)
}

/// The code of a `serde` message, and the field it names for `missing` and `unknown_field`.
fn classify(text: &str) -> (&'static str, Option<String>) {
    if let Some(rest) = text.strip_prefix("missing field `") {
        return ("missing", quoted(rest));
    }
    if let Some(rest) = text.strip_prefix("unknown field `") {
        return ("unknown_field", quoted(rest));
    }
    let code = if text.starts_with("invalid type") {
        "type"
    } else if text.starts_with("unknown variant") {
        "enum"
    } else if text.starts_with("invalid length")
        || text.starts_with("invalid value: integer")
        || text.contains("is not a version")
        || text.contains("out of range")
    {
        "range"
    } else {
        "format"
    };
    (code, None)
}

/// The text up to the closing backtick.
fn quoted(rest: &str) -> Option<String> {
    rest.split_once('`').map(|(field, _)| field.to_owned())
}

/// A JSON Pointer of segments: `""` for none, else `/` before each, with `~` and `/` escaped.
fn pointer<'s>(segments: impl IntoIterator<Item = &'s str>) -> String {
    segments
        .into_iter()
        .map(|segment| format!("/{}", segment.replace('~', "~0").replace('/', "~1")))
        .collect()
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The `InvalidInput` error of one issue; its message names the kind of problem and where.
fn issue(at: &str, code: &str, detail: String) -> Error {
    let what = match code {
        "missing" => "Missing field",
        "unknown_field" => "Unknown field",
        "type" => "Wrong type",
        "enum" => "Unknown value",
        "range" => "Out of range",
        _ => "Invalid format",
    };
    let place = if at.is_empty() {
        "in the input".to_owned()
    } else {
        format!("at {at}")
    };
    let mut error = Error::invalid_input(at, code, detail);
    error.message = format!("{what} {place}.");
    error
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;
    use crate::action::{ErrorData, ErrorKind, Handle};
    use crate::id::LeafId;
    use crate::storage::Version;

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code, reason = "only decoding is tested")]
    struct Input {
        leaf: LeafId,
        site: Handle,
        base_version: Version,
        #[serde(default)]
        mode: Mode,
        tags: Option<Vec<u8>>,
        nested: Option<Nested>,
    }

    #[derive(Debug, Default, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        #[default]
        Ok,
        Unchanged,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code, reason = "only decoding is tested")]
    struct Nested {
        size: u32,
    }

    const LEAF: &str = "5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10";

    fn first_issue(input: Value) -> (String, String) {
        let error =
            decode::<Input>("note_touch", input, &["tags".to_owned()]).expect_err("refused");
        assert_eq!(error.kind, ErrorKind::InvalidInput);
        match error.data {
            ErrorData::InvalidInput { issues } => {
                let issue = issues.into_iter().next().expect("one issue");
                (issue.pointer, issue.code)
            }
            other => panic!("not invalid_input: {other:?}"),
        }
    }

    fn pair(pointer: &str, code: &str) -> (String, String) {
        (pointer.to_owned(), code.to_owned())
    }

    #[test]
    fn each_situation_of_actions_5_2_has_its_code_and_pointer() {
        let cases = [
            (
                json!({ "leaf": LEAF, "base_version": 1 }),
                pair("/site", "missing"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "foo": 1 }),
                pair("/foo", "unknown_field"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": "1" }),
                pair("/base_version", "type"),
            ),
            (
                json!({ "leaf": "person-1", "site": "demo-en", "base_version": 1 }),
                pair("/leaf", "format"),
            ),
            (
                json!({ "leaf": LEAF, "site": "Demo EN", "base_version": 1 }),
                pair("/site", "format"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "mode": "loud" }),
                pair("/mode", "enum"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 0 }),
                pair("/base_version", "range"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": -1 }),
                pair("/base_version", "range"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "tags": [1, 300] }),
                pair("/tags/1", "range"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "nested": { "size": "x" } }),
                pair("/nested/size", "type"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "nested": { "a/b": 1 } }),
                pair("/nested/a~1b", "unknown_field"),
            ),
            (
                json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "tags": null }),
                pair("/tags", "type"),
            ),
            (json!([1, 2]), pair("", "type")),
        ];

        for (input, expected) in cases {
            assert_eq!(first_issue(input.clone()), expected, "{input}");
        }
    }

    #[test]
    fn the_messages_name_the_field() {
        let error = decode::<Input>(
            "leaf_update",
            json!({ "leaf": LEAF, "site": "demo-en", "base_version": 1, "foo": 1 }),
            &[],
        )
        .expect_err("refused");

        assert_eq!(error.message, "Unknown field at /foo.");
        assert_eq!(
            error.to_json()["error"]["issues"][0]["message"],
            "leaf_update has no input field `foo`."
        );
    }

    #[test]
    fn a_valid_input_decodes() {
        let input: Input = decode(
            "note_touch",
            json!({ "leaf": LEAF, "site": "demo-en", "base_version": 3, "mode": "unchanged" }),
            &[],
        )
        .expect("decodes");

        assert_eq!(input.base_version, Version::new(3).expect("a version"));
        assert!(matches!(input.mode, Mode::Unchanged));
    }
}

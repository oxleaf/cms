//! The arguments of a generated command (docs/spec/actions.md 11.4): the common flags, `--input`
//! and one flag per top-level input field, whose values are parsed by the field's schema type.
//!
//! The command builds the input and hands it to the dispatcher unchanged: unknown keys, missing
//! keys, types and content rules are the dispatcher's validation, so the CLI rejects exactly what
//! the other channels reject. What the CLI itself refuses is a command line it cannot read: a flag
//! that is neither a common flag nor a field, a flag given twice, an `--input` that is not a JSON
//! object, a file that cannot be read, a stray argument. Each is `InvalidInput` with a pointer to
//! the field or `""` (rule 4). A command never prompts and reads standard input only for
//! `--input -` (rule 5).

use std::collections::BTreeSet;

use serde_json::{Map, Number, Value};

use crate::action::Error;

/// How the value of a field flag is read (11.4, the table of value forms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A string: identifier, handle, time, text, a value of a string enumeration. The text as given.
    Text,
    /// An integer or a number: a decimal number.
    Number,
    /// `--<field>`, `--<field>=true` or `--<field>=false`.
    Boolean,
    /// An object, an array or a union: JSON text, or `@<path>` for a JSON file; a bare word that is
    /// not JSON is a JSON string.
    Json,
}

/// One top-level field of an input schema, as a flag.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    /// The field name: `base_version`.
    pub(crate) name: String,
    /// The flag without its dashes: `base-version`.
    pub(crate) flag: String,
    pub(crate) kind: Kind,
    /// Whether the field accepts `null`: the word `null` is null.
    pub(crate) nullable: bool,
    pub(crate) required: bool,
    /// The schema's `default`, when it has one.
    pub(crate) default: Option<Value>,
    pub(crate) description: Option<String>,
    /// The value form `--help` shows: `string`, `uuid`, `integer`, `en|nl`, `json`, ….
    pub(crate) label: String,
}

/// The fields of an input schema, in the order of its `properties`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Fields(pub(crate) Vec<Field>);

impl Fields {
    /// The fields of a generated input schema (actions.md 5.1): its `properties`, `required` and
    /// local `$defs`.
    pub(crate) fn of(schema: &Value) -> Fields {
        let definitions = schema.get("$defs").and_then(Value::as_object);
        let required: BTreeSet<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|keys| keys.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let Some(Value::Object(properties)) = schema.get("properties") else {
            return Fields::default();
        };
        Fields(
            properties
                .iter()
                .map(|(name, property)| {
                    let shape = Shape::of(property, definitions);
                    Field {
                        name: name.clone(),
                        flag: name.replace('_', "-"),
                        kind: shape.kind,
                        nullable: shape.nullable,
                        required: required.contains(name.as_str()),
                        default: property.get("default").cloned(),
                        description: property
                            .get("description")
                            .or(shape.description.as_ref())
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        label: shape.label,
                    }
                })
                .collect(),
        )
    }

    fn by_flag(&self, flag: &str) -> Option<&Field> {
        self.0.iter().find(|field| field.flag == flag)
    }
}

/// What a field's schema says about its value.
struct Shape {
    kind: Kind,
    nullable: bool,
    label: String,
    description: Option<Value>,
}

impl Shape {
    /// Classifies a schema: a local `$ref` is followed, `null` is noted and left out, a union of
    /// several kinds is JSON.
    fn of(schema: &Value, definitions: Option<&Map<String, Value>>) -> Shape {
        Shape::within(schema, definitions, 0)
    }

    fn within(schema: &Value, definitions: Option<&Map<String, Value>>, depth: u8) -> Shape {
        let json = |nullable: bool| Shape {
            kind: Kind::Json,
            nullable,
            label: "json".to_owned(),
            description: None,
        };
        let Value::Object(object) = schema else {
            return json(false);
        };
        if let Some(Value::String(reference)) = object.get("$ref") {
            let target = reference
                .strip_prefix("#/$defs/")
                .and_then(|name| definitions?.get(name));
            return match target {
                Some(target) if depth < 8 => {
                    let mut shape = Shape::within(target, definitions, depth + 1);
                    shape.description = target.get("description").cloned();
                    shape
                }
                _ => json(false),
            };
        }
        let null_branch = |branch: &Value| branch.get("type") == Some(&Value::from("null"));
        for union in ["anyOf", "oneOf"] {
            if let Some(Value::Array(branches)) = object.get(union) {
                let nullable = branches.iter().any(null_branch);
                let rest: Vec<&Value> = branches.iter().filter(|b| !null_branch(b)).collect();
                return match rest.as_slice() {
                    [only] => {
                        let mut shape = Shape::within(only, definitions, depth + 1);
                        shape.nullable |= nullable;
                        shape
                    }
                    _ => json(nullable),
                };
            }
        }
        if let Some(Value::Array(values)) = object.get("enum") {
            let nullable = values.iter().any(Value::is_null);
            let strings: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
            let others = values.iter().filter(|value| !value.is_null()).count();
            if !strings.is_empty() && strings.len() == others {
                return Shape {
                    kind: Kind::Text,
                    nullable,
                    label: strings.join("|"),
                    description: None,
                };
            }
            return json(nullable);
        }
        if let Some(Value::String(constant)) = object.get("const") {
            return Shape {
                kind: Kind::Text,
                nullable: false,
                label: constant.clone(),
                description: None,
            };
        }
        let types: Vec<&str> = match object.get("type") {
            Some(Value::String(kind)) => vec![kind.as_str()],
            Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let nullable = types.contains(&"null");
        let types: Vec<&str> = types.into_iter().filter(|kind| *kind != "null").collect();
        let (kind, label) = match types.as_slice() {
            ["string"] => (
                Kind::Text,
                object
                    .get("format")
                    .and_then(Value::as_str)
                    .filter(|format| matches!(*format, "uuid" | "date-time"))
                    .unwrap_or("string")
                    .to_owned(),
            ),
            ["integer"] => (Kind::Number, "integer".to_owned()),
            ["number"] | ["integer", "number"] | ["number", "integer"] => {
                (Kind::Number, "number".to_owned())
            }
            ["boolean"] => (Kind::Boolean, "true|false".to_owned()),
            _ => (Kind::Json, "json".to_owned()),
        };
        Shape {
            kind,
            nullable,
            label,
            description: None,
        }
    }
}

/// What a command line says (11.4), with the first problem of each part.
#[derive(Debug)]
pub(crate) struct Parsed {
    /// `--help` (or `-h`) anywhere: print the help, nothing else.
    pub(crate) help: bool,
    /// `--json`: compact output also on a terminal.
    pub(crate) json: bool,
    /// The email of `--as`, if given; an error when `--as` has no value or is given twice.
    pub(crate) actor: Result<Option<String>, Error>,
    /// The input for the dispatcher: the `--input` object, or `{}`, with each field flag's value
    /// set on its key; or the first problem of the command line in argument order.
    pub(crate) input: Result<Value, Error>,
}

/// Reads a command line. `read_input` reads standard input for `--input -`; it runs only then.
pub(crate) fn parse(
    raw: &[String],
    fields: &Fields,
    command: &str,
    read_input: impl FnOnce() -> std::io::Result<String>,
) -> Parsed {
    let mut parser = Parser {
        raw,
        position: 0,
        command,
        read_input: Some(read_input),
        help: false,
        json: false,
        actor: None,
        actor_problem: None,
        input: None,
        values: Map::new(),
        problem: None,
        seen: BTreeSet::new(),
    };
    while let Some(argument) = parser.next() {
        parser.argument(argument, fields);
    }
    let input = match parser.problem {
        Some(problem) => Err(problem),
        None => {
            let mut input = parser.input.unwrap_or_default();
            input.extend(parser.values);
            Ok(Value::Object(input))
        }
    };
    Parsed {
        help: parser.help,
        json: parser.json,
        actor: match parser.actor_problem {
            Some(problem) => Err(problem),
            None => Ok(parser.actor),
        },
        input,
    }
}

struct Parser<'a, F> {
    raw: &'a [String],
    position: usize,
    command: &'a str,
    read_input: Option<F>,
    help: bool,
    json: bool,
    actor: Option<String>,
    actor_problem: Option<Error>,
    /// The `--input` object, once read.
    input: Option<Map<String, Value>>,
    /// The values of the field flags, by field name.
    values: Map<String, Value>,
    /// The first problem of the command line outside `--as`.
    problem: Option<Error>,
    /// The flags given so far, without their dashes.
    seen: BTreeSet<String>,
}

impl<'a, F: FnOnce() -> std::io::Result<String>> Parser<'a, F> {
    fn next(&mut self) -> Option<&'a str> {
        let argument = self.raw.get(self.position)?;
        self.position += 1;
        Some(argument)
    }

    /// The next argument when it is exactly `true` or `false`: the value of a boolean flag
    /// written with a space.
    fn next_boolean(&mut self) -> Option<bool> {
        let value = match self.raw.get(self.position).map(String::as_str) {
            Some("true") => true,
            Some("false") => false,
            _ => return None,
        };
        self.position += 1;
        Some(value)
    }

    fn fail(&mut self, error: Error) {
        self.problem.get_or_insert(error);
    }

    fn argument(&mut self, argument: &str, fields: &Fields) {
        if argument == "--help" || argument == "-h" {
            self.help = true;
            return;
        }
        let Some(body) = argument.strip_prefix("--").filter(|body| !body.is_empty()) else {
            self.fail(Error::invalid_input(
                "",
                "unknown_field",
                format!(
                    "{} takes flags only; `{argument}` is not one.",
                    self.command
                ),
            ));
            return;
        };
        let (flag, inline) = match body.split_once('=') {
            Some((flag, value)) => (flag.to_owned(), Some(value.to_owned())),
            None => (body.to_owned(), None),
        };
        let repeated = !self.seen.insert(flag.clone());
        match flag.as_str() {
            "json" => {
                if repeated {
                    return self.fail(given_twice("", "--json"));
                }
                match inline.as_deref() {
                    None | Some("true") => self.json = true,
                    Some("false") => self.json = false,
                    Some(_) => self.fail(Error::invalid_input(
                        "",
                        "type",
                        "--json takes no value, or true or false.",
                    )),
                }
            }
            "as" => {
                let value = inline.or_else(|| self.next().map(str::to_owned));
                let problem = if repeated {
                    Some(given_twice("", "--as"))
                } else if value.is_none() {
                    Some(Error::invalid_input(
                        "",
                        "missing",
                        "--as needs the email address of a user.",
                    ))
                } else {
                    None
                };
                match problem {
                    Some(problem) => {
                        self.actor_problem.get_or_insert(problem);
                    }
                    None => self.actor = value,
                }
            }
            "input" => {
                let value = inline.or_else(|| self.next().map(str::to_owned));
                if repeated {
                    return self.fail(given_twice("", "--input"));
                }
                let Some(value) = value else {
                    return self.fail(Error::invalid_input(
                        "",
                        "missing",
                        "--input needs a JSON object, @<path> or -.",
                    ));
                };
                match self.input_object(&value) {
                    Ok(object) => self.input = Some(object),
                    Err(error) => self.fail(error),
                }
            }
            _ => {
                let Some(field) = fields.by_flag(&flag) else {
                    let name = flag.replace('-', "_");
                    return self.fail(Error::invalid_input(
                        &pointer(&name),
                        "unknown_field",
                        format!("{} has no flag --{flag}.", self.command),
                    ));
                };
                if repeated {
                    return self.fail(given_twice(&pointer(&field.name), &format!("--{flag}")));
                }
                let value = match field.kind {
                    Kind::Boolean => match inline {
                        Some(text) => Some(text),
                        None => Some(self.next_boolean().unwrap_or(true).to_string()),
                    },
                    _ => inline.or_else(|| self.next().map(str::to_owned)),
                };
                let Some(value) = value else {
                    return self.fail(Error::invalid_input(
                        &pointer(&field.name),
                        "missing",
                        format!("--{flag} needs a value."),
                    ));
                };
                match value_of(field, &value) {
                    Ok(value) => {
                        self.values.insert(field.name.clone(), value);
                    }
                    Err(error) => self.fail(error),
                }
            }
        }
    }

    /// The object of `--input`: JSON text, `@<path>` or `-` (standard input).
    fn input_object(&mut self, value: &str) -> Result<Map<String, Value>, Error> {
        let text = if value == "-" {
            let read = self.read_input.take().map_or_else(
                || Err(std::io::Error::other("standard input was read already")),
                |read| read(),
            );
            read.map_err(|error| {
                Error::invalid_input(
                    "",
                    "format",
                    format!("Standard input cannot be read: {error}."),
                )
            })?
        } else if let Some(path) = value.strip_prefix('@') {
            read_file("", path)?
        } else {
            value.to_owned()
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(object)) => Ok(object),
            Ok(_) => Err(Error::invalid_input(
                "",
                "type",
                "--input is not a JSON object.",
            )),
            Err(error) => Err(Error::invalid_input(
                "",
                "format",
                format!("--input is not JSON: {error}."),
            )),
        }
    }
}

/// The value of a field flag, by the field's kind (11.4).
fn value_of(field: &Field, text: &str) -> Result<Value, Error> {
    if field.nullable && text == "null" {
        return Ok(Value::Null);
    }
    Ok(match field.kind {
        Kind::Text => Value::from(text),
        Kind::Number => number(text).map_or_else(|| Value::from(text), Value::Number),
        Kind::Boolean => match text {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            // Not a boolean: the dispatcher answers the wrong type.
            other => Value::from(other),
        },
        Kind::Json => {
            if let Some(path) = text.strip_prefix('@') {
                let content = read_file(&pointer(&field.name), path)?;
                serde_json::from_str(&content).map_err(|error| {
                    Error::invalid_input(
                        &pointer(&field.name),
                        "format",
                        format!("The file {path} does not hold JSON: {error}."),
                    )
                })?
            } else {
                serde_json::from_str(text).unwrap_or_else(|_| Value::from(text))
            }
        }
    })
}

/// A decimal number; `None` for text that is none, which then goes to the dispatcher as a string.
fn number(text: &str) -> Option<Number> {
    if let Ok(integer) = text.parse::<i64>() {
        return Some(Number::from(integer));
    }
    if let Ok(integer) = text.parse::<u64>() {
        return Some(Number::from(integer));
    }
    let decimal = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'));
    if !decimal {
        return None;
    }
    text.parse::<f64>().ok().and_then(Number::from_f64)
}

/// The text of a file; `InvalidInput` at `pointer` when it cannot be read.
fn read_file(pointer: &str, path: &str) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|error| {
        Error::invalid_input(
            pointer,
            "format",
            format!("The file {path} cannot be read: {error}."),
        )
    })
}

fn given_twice(pointer: &str, flag: &str) -> Error {
    Error::invalid_input(pointer, "type", format!("{flag} is given twice."))
}

/// The JSON Pointer (RFC 6901) of a top-level key.
fn pointer(key: &str) -> String {
    format!("/{}", key.replace('~', "~0").replace('/', "~1"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::action::{ErrorData, ErrorKind};

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "leaf": { "type": "string", "format": "uuid", "description": "The leaf." },
                "site": { "type": "string", "pattern": "^[a-z]+$" },
                "base_version": { "type": "integer", "minimum": 1 },
                "fields": { "type": "object" },
                "slug": { "type": ["string", "null"] },
                "featured": { "type": "boolean" },
                "admin_language": { "$ref": "#/$defs/AdminLanguage", "default": "en" },
                "position": { "anyOf": [{ "type": "string" }, { "type": "object" }] },
                "score": { "type": "number" }
            },
            "required": ["leaf", "site", "base_version"],
            "additionalProperties": false,
            "$defs": { "AdminLanguage": { "type": "string", "enum": ["en", "nl"] } }
        })
    }

    fn parse_all(raw: &[&str]) -> Parsed {
        let raw: Vec<String> = raw.iter().map(|text| (*text).to_owned()).collect();
        parse(&raw, &Fields::of(&schema()), "oxleaf:leaf:update", || {
            Ok(r#"{"site":"from-stdin"}"#.to_owned())
        })
    }

    #[track_caller]
    fn issue(error: &Error) -> (String, String) {
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
        match &error.data {
            ErrorData::InvalidInput { issues } => {
                (issues[0].pointer.clone(), issues[0].code.clone())
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_fields_take_their_kinds_from_the_schema() {
        let fields = Fields::of(&schema());
        let kinds: Vec<(&str, &str, Kind, bool, bool)> = fields
            .0
            .iter()
            .map(|field| {
                (
                    field.flag.as_str(),
                    field.label.as_str(),
                    field.kind,
                    field.nullable,
                    field.required,
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("leaf", "uuid", Kind::Text, false, true),
                ("site", "string", Kind::Text, false, true),
                ("base-version", "integer", Kind::Number, false, true),
                ("fields", "json", Kind::Json, false, false),
                ("slug", "string", Kind::Text, true, false),
                ("featured", "true|false", Kind::Boolean, false, false),
                ("admin-language", "en|nl", Kind::Text, false, false),
                ("position", "json", Kind::Json, false, false),
                ("score", "number", Kind::Number, false, false),
            ]
        );
        assert_eq!(fields.0[0].description.as_deref(), Some("The leaf."));
        assert_eq!(fields.0[6].default, Some(json!("en")));
    }

    #[test]
    fn field_flags_are_parsed_by_type() {
        let parsed = parse_all(&[
            "--leaf",
            "0b7c0000-0000-4000-8000-000000000001",
            "--site=demo-en",
            "--base-version",
            "7",
            "--fields",
            r#"{"title":"Contact us"}"#,
            "--slug",
            "null",
            "--featured",
            "--admin-language",
            "nl",
            "--position",
            "last",
            "--score",
            "2.5",
        ]);
        assert_eq!(
            parsed.input.expect("an input"),
            json!({
                "leaf": "0b7c0000-0000-4000-8000-000000000001",
                "site": "demo-en",
                "base_version": 7,
                "fields": { "title": "Contact us" },
                "slug": null,
                "featured": true,
                "admin_language": "nl",
                "position": "last",
                "score": 2.5
            })
        );
        assert!(!parsed.help);
        assert!(!parsed.json);
        assert_eq!(parsed.actor.expect("no actor problem"), None);
    }

    #[test]
    fn a_boolean_takes_true_or_false_after_it_or_after_an_equals_sign() {
        let spaced = parse_all(&["--featured", "false", "--site", "x"]);
        assert_eq!(
            spaced.input.expect("an input"),
            json!({ "featured": false, "site": "x" })
        );
        let inline = parse_all(&["--featured=false"]);
        assert_eq!(
            inline.input.expect("an input"),
            json!({ "featured": false })
        );
    }

    #[test]
    fn a_value_that_is_not_of_its_type_goes_to_the_dispatcher_as_given() {
        let parsed = parse_all(&["--base-version", "seven", "--featured=yes"]);
        assert_eq!(
            parsed.input.expect("an input"),
            json!({ "base_version": "seven", "featured": "yes" })
        );
    }

    #[test]
    fn the_flags_replace_the_keys_of_input() {
        let parsed = parse_all(&[
            "--input",
            r#"{"site":"demo-nl","base_version":3,"foo":1}"#,
            "--site",
            "demo-en",
        ]);
        // `foo` stays: unknown keys are the dispatcher's to refuse.
        assert_eq!(
            parsed.input.expect("an input"),
            json!({ "site": "demo-en", "base_version": 3, "foo": 1 })
        );
        let stdin = parse_all(&["--input", "-"]);
        assert_eq!(
            stdin.input.expect("an input"),
            json!({ "site": "from-stdin" })
        );
    }

    #[test]
    fn the_common_flags_are_read() {
        let parsed = parse_all(&["--as", "ada@oxleaf.test", "--json", "--help"]);
        assert!(parsed.help);
        assert!(parsed.json);
        assert_eq!(
            parsed.actor.expect("an actor").as_deref(),
            Some("ada@oxleaf.test")
        );
        let short = parse_all(&["-h"]);
        assert!(short.help);
    }

    #[test]
    fn a_command_line_the_cli_cannot_read_is_invalid_input_with_a_pointer() {
        let cases: [(&[&str], &str, &str); 9] = [
            (&["--colour", "blue"], "/colour", "unknown_field"),
            (&["--site", "a", "--site", "b"], "/site", "type"),
            (&["--input", "[1]"], "", "type"),
            (&["--input", "{"], "", "format"),
            (&["--input", "@/no/such/file.json"], "", "format"),
            (&["--input", "{}", "--input", "{}"], "", "type"),
            (&["--fields", "@/no/such/file.json"], "/fields", "format"),
            (&["--site"], "/site", "missing"),
            (&["stray"], "", "unknown_field"),
        ];
        for (raw, expected_pointer, expected_code) in cases {
            let parsed = parse_all(raw);
            let error = parsed.input.expect_err("a problem");
            assert_eq!(
                issue(&error),
                (expected_pointer.to_owned(), expected_code.to_owned()),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn the_first_problem_in_argument_order_wins() {
        let parsed = parse_all(&["--colour", "blue", "--site", "a", "--site", "b"]);
        assert_eq!(issue(&parsed.input.expect_err("a problem")).0, "/colour");
    }

    #[test]
    fn an_as_without_a_value_or_given_twice_is_a_problem_of_the_actor() {
        let missing = parse_all(&["--as"]);
        assert_eq!(issue(&missing.actor.expect_err("a problem")).0, "");
        let twice = parse_all(&["--as", "a@x.test", "--as", "b@x.test"]);
        assert_eq!(issue(&twice.actor.expect_err("a problem")).1, "type");
        assert!(twice.input.is_ok());
    }

    #[test]
    fn standard_input_is_read_only_for_input_dash() {
        let raw = vec!["--site".to_owned(), "x".to_owned()];
        let parsed = parse(&raw, &Fields::of(&schema()), "c", || {
            panic!("standard input was read")
        });
        assert!(parsed.input.is_ok());
    }
}

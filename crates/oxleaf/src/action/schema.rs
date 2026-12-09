//! Input and output schemas: JSON Schema draft 2020-12, generated once at boot from the Rust types
//! with `schemars` and stored in the registry entries.
//!
//! An input schema's root object has `$schema`, `title` (the struct name), `description`
//! (`META.description`), `type: "object"`, `properties`, `required`, `additionalProperties:
//! false` and, for shared definitions, `$defs` with local references only. Object keys keep the
//! order they are built in, so the schema of an entry is byte-identical on every boot of the
//! same build.
//!
//! The rules of the field types:
//!
//! - identifiers (`LeafId`, `UserId`, …): `{ "type": "string", "format": "uuid" }`;
//! - a type handle ([`Handle`]): `{ "type": "string", "pattern": …, "maxLength": 64 }`;
//! - `Version`, a revision number and `page`: `{ "type": "integer", "minimum": 1 }` (for a plain
//!   integer field add `#[schemars(range(min = 1))]`); the `format` that `schemars` gives Rust
//!   integers (`uint32`, `int64`, …) is left out;
//! - a time: `{ "type": "string", "format": "date-time" }`;
//! - an enumeration: `{ "enum": [ … ] }` with the wire forms.
//!
//! **Optional and nullable.** A field is in `required` unless it is an `Option` or has a serde
//! default. An optional field may be left out, but `null` is accepted only where the catalogue says
//! "or null": such a field carries `#[schemars(extend("x-oxleaf-nullable" = true))]`. Every other
//! optional field loses `null` from its schema, and the decoder answers `null` for it with
//! `InvalidInput` (`type`), so the schema and the decoder agree.

use std::borrow::Cow;
use std::fmt;
use std::ops::Deref;

use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde_json::{Map, Value, json};

/// The marker of a field that accepts `null` ("or null" in the catalogue). It is removed from the
/// published schema.
pub(crate) const NULLABLE: &str = "x-oxleaf-nullable";

/// The meta-schema of every generated schema.
const DRAFT_2020_12: &str = "https://json-schema.org/draft/2020-12/schema";

/// The pattern of a type handle.
const HANDLE_PATTERN: &str = "^[a-z][a-z0-9]*(-[a-z0-9]+)*$";

/// A type handle in an input (a site, site group, content type, panel, role or transform):
/// lowercase kebab-case, at most 64 characters. Decoding a string that is not one is `InvalidInput`
/// with the code `format`; whether the handle exists is checked against the registries when the
/// action runs.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(String);

impl Handle {
    /// The handle of a text.
    ///
    /// # Errors
    ///
    /// The text back when it is not a type handle.
    pub fn new(text: impl Into<String>) -> Result<Handle, String> {
        let text = text.into();
        if crate::site::is_type_handle(&text) {
            Ok(Handle(text))
        } else {
            Err(text)
        }
    }

    /// The handle as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The handle as an owned string.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl Deref for Handle {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Handle {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Handle {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Handle {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl serde::Serialize for Handle {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Handle {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Handle, D::Error> {
        let text = String::deserialize(deserializer)?;
        Handle::new(text).map_err(|text| {
            serde::de::Error::custom(format!(
                "{text:?} is not a handle: lowercase kebab-case, at most 64 characters"
            ))
        })
    }
}

impl JsonSchema for Handle {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Handle".into()
    }

    fn schema_id() -> Cow<'static, str> {
        "oxleaf::action::Handle".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({ "type": "string", "pattern": HANDLE_PATTERN, "maxLength": 64 })
    }
}

/// The input schema of an entry, and the optional fields that never take `null`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InputSchema {
    pub(crate) schema: Value,
    pub(crate) non_nullable: Vec<String>,
}

/// The input schema of `T`: the root object with `title` and `description`.
///
/// # Errors
///
/// A sentence when `T` is not an object that rejects unknown keys (`#[serde(deny_unknown_fields)]`),
/// which a registration must fix.
pub(crate) fn input_schema<T: JsonSchema>(
    title: &str,
    description: &str,
) -> Result<InputSchema, String> {
    let generated = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>();
    let Value::Object(mut root) = Value::from(generated) else {
        return Err(format!("the input of {title} is not a JSON object"));
    };
    if root.get("type") != Some(&json!("object")) {
        return Err(format!("the input of {title} is not a JSON object"));
    }
    if root.get("additionalProperties") != Some(&Value::Bool(false)) {
        return Err(format!(
            "the input of {title} accepts unknown keys: it needs #[serde(deny_unknown_fields)]"
        ));
    }
    let required: Vec<String> = root
        .get("required")
        .and_then(Value::as_array)
        .map(|keys| {
            keys.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut non_nullable = Vec::new();
    if let Some(Value::Object(properties)) = root.get_mut("properties") {
        for (key, property) in properties.iter_mut() {
            let marked = property
                .as_object_mut()
                .and_then(|object| object.remove(NULLABLE))
                .is_some_and(|value| value == Value::Bool(true));
            if marked || required.contains(key) {
                continue;
            }
            if strip_null(property) {
                non_nullable.push(key.clone());
            }
        }
    }
    let mut root = Value::Object(root);
    tidy(&mut root);
    let Value::Object(mut root) = root else {
        unreachable!("tidy keeps the root an object")
    };

    let mut schema = Map::new();
    schema.insert(
        "$schema".to_owned(),
        root.remove("$schema")
            .unwrap_or_else(|| Value::from(DRAFT_2020_12)),
    );
    schema.insert("title".to_owned(), Value::from(title));
    schema.insert("description".to_owned(), Value::from(description));
    schema.insert("type".to_owned(), Value::from("object"));
    schema.insert(
        "properties".to_owned(),
        root.remove("properties")
            .unwrap_or_else(|| Value::Object(Map::new())),
    );
    schema.insert(
        "required".to_owned(),
        root.remove("required")
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    schema.insert("additionalProperties".to_owned(), Value::Bool(false));
    for key in ["title", "description", "type", "additionalProperties"] {
        root.remove(key);
    }
    let definitions = root.remove("$defs");
    schema.extend(root);
    if let Some(definitions) = definitions {
        schema.insert("$defs".to_owned(), definitions);
    }
    Ok(InputSchema {
        schema: Value::Object(schema),
        non_nullable,
    })
}

/// The output schema of `T`: how it serializes, as JSON Schema 2020-12.
pub(crate) fn output_schema<T: JsonSchema>() -> Value {
    let generated = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>();
    let mut schema = Value::from(generated);
    tidy(&mut schema);
    schema
}

/// Removes `null` from the schema of an optional field: from a `type` list, from an `enum`, or
/// the `{ "type": "null" }` branch of an `anyOf`. Returns whether it removed anything.
fn strip_null(schema: &mut Value) -> bool {
    let Value::Object(object) = schema else {
        return false;
    };
    let mut stripped = false;
    if let Some(Value::Array(types)) = object.get_mut("type") {
        let before = types.len();
        types.retain(|kind| kind != "null");
        stripped |= types.len() != before;
        if let [single] = types.as_slice() {
            let single = single.clone();
            object.insert("type".to_owned(), single);
        }
    }
    if let Some(Value::Array(values)) = object.get_mut("enum") {
        let before = values.len();
        values.retain(|value| !value.is_null());
        stripped |= values.len() != before;
    }
    let null_branch = |branch: &Value| branch == &json!({ "type": "null" });
    if let Some(Value::Array(branches)) = object.get("anyOf")
        && branches.iter().any(null_branch)
    {
        let mut rest: Vec<Value> = branches
            .iter()
            .filter(|branch| !null_branch(branch))
            .cloned()
            .collect();
        stripped = true;
        if rest.len() == 1 {
            object.remove("anyOf");
            if let Some(Value::Object(only)) = rest.pop() {
                for (key, value) in only {
                    object.insert(key, value);
                }
            }
        } else {
            object.insert("anyOf".to_owned(), Value::Array(rest));
        }
    }
    if object.get("default") == Some(&Value::Null) {
        object.remove("default");
    }
    stripped
}

/// Leaves out what the published schemas do not carry, everywhere in the tree: the `format` that
/// `schemars` gives Rust numbers (`uint32`, `int64`, `double`, …) and a `default` of `null`.
fn tidy(value: &mut Value) {
    match value {
        Value::Object(object) => {
            merge_unit_variants(object);
            if let Some(Value::String(format)) = object.get("format")
                && is_number_format(format)
            {
                object.remove("format");
            }
            if object.get("default") == Some(&Value::Null) {
                object.remove("default");
            }
            for child in object.values_mut() {
                tidy(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(tidy),
        _ => {}
    }
}

/// Merges the branches of a `oneOf` that are each one string constant into one
/// `{ "type": "string", "enum": [ … ] }` branch, at the place of the first, and makes that branch
/// the schema itself when no other branch is left. `schemars` gives a unit variant with rustdoc a
/// branch of its own, `{ "type": "string", "const": …, "description": … }`, where an undocumented
/// one joins the enumeration; the published form of an enumeration is one `enum` of the wire
/// forms, so the variants' own descriptions are dropped.
fn merge_unit_variants(object: &mut Map<String, Value>) {
    fn is_constant(branch: &Value) -> bool {
        branch.as_object().is_some_and(|branch| {
            branch.get("type") == Some(&json!("string"))
                && branch.get("const").is_some_and(Value::is_string)
                && branch
                    .keys()
                    .all(|key| matches!(key.as_str(), "type" | "const" | "description" | "title"))
        })
    }
    let Some(Value::Array(branches)) = object.get("oneOf") else {
        return;
    };
    if !branches.iter().any(is_constant) {
        return;
    }
    let Some(Value::Array(branches)) = object.remove("oneOf") else {
        return;
    };
    let mut values = Vec::new();
    let mut merged: Vec<Value> = Vec::new();
    let mut place = None;
    for branch in branches {
        if is_constant(&branch) {
            values.push(branch["const"].clone());
            if place.is_none() {
                place = Some(merged.len());
                merged.push(Value::Null);
            }
        } else {
            merged.push(branch);
        }
    }
    let enumeration = json!({ "type": "string", "enum": values });
    match (place, merged.len()) {
        (Some(_), 1) => {
            if let Value::Object(enumeration) = enumeration {
                object.extend(enumeration);
            }
        }
        (Some(index), _) => {
            merged[index] = enumeration;
            object.insert("oneOf".to_owned(), Value::Array(merged));
        }
        (None, _) => {
            object.insert("oneOf".to_owned(), Value::Array(merged));
        }
    }
}

/// A `format` of a Rust number type: `int8` to `int64`, `uint`, `uint8` to `uint64`, `float`,
/// `double`.
fn is_number_format(format: &str) -> bool {
    let digits = |rest: &str| rest.is_empty() || rest.bytes().all(|byte| byte.is_ascii_digit());
    format
        .strip_prefix("uint")
        .or_else(|| format.strip_prefix("int"))
        .is_some_and(digits)
        || format == "float"
        || format == "double"
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::id::LeafId;
    use crate::storage::Version;

    /// Says what it is about.
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code, reason = "only its schema is read")]
    struct Sample {
        /// The leaf.
        leaf: LeafId,
        site: Handle,
        base_version: Version,
        slug: Option<String>,
        #[schemars(extend("x-oxleaf-nullable" = true))]
        parent: Option<LeafId>,
        #[serde(default)]
        #[schemars(range(min = 1))]
        page: Option<u32>,
        #[serde(default = "one")]
        count: u64,
        mode: Option<Mode>,
    }

    fn one() -> u64 {
        1
    }

    #[derive(Deserialize, Serialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        Ok,
        FailAfterWrite,
    }

    /// An enumeration whose variants have rustdoc.
    #[derive(Deserialize, Serialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Documented {
        /// The first.
        First,
        /// The second.
        SecondOne,
        /// One with data.
        Data(u32),
    }

    /// Holds the documented enumerations.
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code, reason = "only its schema is read")]
    struct WithDocumented {
        /// Only unit variants.
        mode: DocumentedUnits,
        /// Unit variants and one with data.
        mixed: Documented,
    }

    /// Only unit variants, each with rustdoc.
    #[derive(Deserialize, Serialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum DocumentedUnits {
        /// The first.
        First,
        /// The second.
        SecondOne,
    }

    #[test]
    fn documented_unit_variants_are_published_as_one_enum() {
        let input =
            input_schema::<WithDocumented>("WithDocumented", "A sample.").expect("a schema");
        let definitions = &input.schema["$defs"];

        let units = &definitions["DocumentedUnits"];
        assert_eq!(units["type"], "string", "{units}");
        assert_eq!(units["enum"], json!(["first", "second_one"]), "{units}");
        assert!(units.get("oneOf").is_none(), "{units}");
        assert_eq!(
            units["description"],
            "Only unit variants, each with rustdoc."
        );
        let mixed = &definitions["Documented"]["oneOf"];
        assert_eq!(
            mixed[0],
            json!({ "type": "string", "enum": ["first", "second_one"] }),
            "{mixed}"
        );
        assert_eq!(mixed.as_array().map(Vec::len), Some(2), "{mixed}");
        assert_eq!(
            output_schema::<DocumentedUnits>()["enum"],
            json!(["first", "second_one"])
        );
    }

    #[derive(Deserialize, JsonSchema)]
    #[allow(dead_code, reason = "only its schema is read")]
    struct Open {
        name: String,
    }

    #[test]
    fn the_root_object_has_the_members_of_actions_5_1_in_a_fixed_order() {
        let input = input_schema::<Sample>("Sample", "A sample.").expect("a schema");
        let schema = &input.schema;
        let keys: Vec<&str> = schema
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();

        assert_eq!(
            keys,
            [
                "$schema",
                "title",
                "description",
                "type",
                "properties",
                "required",
                "additionalProperties",
                "$defs"
            ]
        );
        assert_eq!(schema["$schema"], DRAFT_2020_12);
        assert_eq!(schema["title"], "Sample");
        assert_eq!(schema["description"], "A sample.");
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["leaf", "site", "base_version"]));
        let properties = &schema["properties"];
        assert_eq!(
            properties["leaf"],
            json!({ "description": "The leaf.", "type": "string", "format": "uuid" })
        );
        assert_eq!(
            properties["site"],
            json!({ "type": "string", "pattern": HANDLE_PATTERN, "maxLength": 64 })
        );
        assert_eq!(
            properties["base_version"],
            json!({ "type": "integer", "minimum": 1 })
        );
        assert_eq!(properties["slug"], json!({ "type": "string" }));
        assert_eq!(
            properties["parent"],
            json!({ "type": ["string", "null"], "format": "uuid" })
        );
        assert_eq!(
            properties["page"],
            json!({ "type": "integer", "minimum": 1 })
        );
        assert_eq!(properties["count"]["type"], "integer");
        assert!(properties["count"].get("format").is_none());
        assert_eq!(properties["mode"], json!({ "$ref": "#/$defs/Mode" }));
        assert_eq!(
            schema["$defs"]["Mode"]["enum"],
            json!(["ok", "fail_after_write"])
        );
        assert_eq!(input.non_nullable, ["slug", "page", "mode"]);
    }

    #[test]
    fn the_schema_is_the_same_on_every_generation() {
        let first = input_schema::<Sample>("Sample", "A sample.").expect("a schema");
        let second = input_schema::<Sample>("Sample", "A sample.").expect("a schema");

        assert_eq!(
            serde_json::to_string(&first.schema).expect("serializes"),
            serde_json::to_string(&second.schema).expect("serializes")
        );
    }

    #[test]
    fn an_input_that_accepts_unknown_keys_is_refused() {
        assert_eq!(
            input_schema::<Open>("Open", "Open.").map(|input| input.schema),
            Err(
                "the input of Open accepts unknown keys: it needs #[serde(deny_unknown_fields)]"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_handle_is_lowercase_kebab_case_of_at_most_64_characters() {
        assert_eq!(
            Handle::new("demo-en").map(Handle::into_string),
            Ok("demo-en".to_owned())
        );
        for text in [
            "Demo",
            "demo_en",
            "-demo",
            "demo-",
            "",
            "1demo",
            &"a".repeat(65),
        ] {
            assert!(Handle::new(text).is_err(), "{text}");
        }
        assert!(serde_json::from_value::<Handle>(json!("demo en")).is_err());
        assert_eq!(
            serde_json::to_value(Handle::new("lab-en").expect("a handle")).expect("serializes"),
            json!("lab-en")
        );
    }

    #[test]
    fn number_formats_are_recognized() {
        for format in [
            "uint", "uint8", "uint32", "uint64", "int16", "int64", "float", "double",
        ] {
            assert!(is_number_format(format), "{format}");
        }
        for format in ["uuid", "date-time", "integer", "uint64x"] {
            assert!(!is_number_format(format), "{format}");
        }
    }
}

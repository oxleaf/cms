//! Validation problems and their two tiers.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::path::FieldPath;

/// The tier of a problem; wire form `save`, `publish`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// The value is invalid: it blocks saving and publishing.
    Save,
    /// A required field is empty or a collection has fewer items than its minimum: it blocks
    /// publishing only.
    Publish,
}

impl Tier {
    /// The wire form.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Tier::Save => "save",
            Tier::Publish => "publish",
        }
    }
}

/// One validation problem: where, which message key, its arguments and its tier. It never
/// carries translated text. In JSON it is exactly
/// `{ "path": "summary", "key": "validation.maxLength", "args": { "max": 300 }, "tier": "save" }`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Problem {
    /// The path of the field the problem is about.
    pub path: FieldPath,
    /// A message key ([`MESSAGE_KEYS`](super::MESSAGE_KEYS), or `validation.missingItem`).
    pub key: String,
    /// Numbers, strings or null only.
    pub args: Map<String, Value>,
    /// Whether the problem blocks saving or only publishing.
    pub tier: Tier,
}

impl Problem {
    /// A problem without arguments.
    #[must_use]
    pub fn new(path: FieldPath, key: &str, tier: Tier) -> Problem {
        Problem {
            path,
            key: key.to_owned(),
            args: Map::new(),
            tier,
        }
    }

    /// The problem with one more argument: a number, a string or null.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<ArgValue>) -> Problem {
        self.args.insert(name.to_owned(), value.into().0);
        self
    }
}

/// The value of a problem's argument: a number, a string or null, nothing else.
#[derive(Clone, PartialEq, Debug)]
pub struct ArgValue(Value);

impl From<i64> for ArgValue {
    fn from(value: i64) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

impl From<u32> for ArgValue {
    fn from(value: u32) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

impl From<u64> for ArgValue {
    fn from(value: u64) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

impl From<usize> for ArgValue {
    fn from(value: usize) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

/// A finite number; a non-finite one becomes null (JSON has no such number).
impl From<f64> for ArgValue {
    fn from(value: f64) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

impl From<&str> for ArgValue {
    fn from(value: &str) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

impl From<String> for ArgValue {
    fn from(value: String) -> ArgValue {
        ArgValue(Value::from(value))
    }
}

/// `None` is null.
impl<T: Into<ArgValue>> From<Option<T>> for ArgValue {
    fn from(value: Option<T>) -> ArgValue {
        value.map_or(ArgValue(Value::Null), Into::into)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn arguments_are_numbers_strings_or_null() {
        let problem = Problem::new(FieldPath::from("x"), "blocks.min", Tier::Publish)
            .with("min", 1_u32)
            .with("block", None::<&str>)
            .with("ratio", 0.5)
            .with("reason", "unknown_node");

        assert_eq!(
            serde_json::to_value(&problem).expect("serializable"),
            json!({ "path": "x", "key": "blocks.min", "args": { "min": 1, "block": null, "ratio": 0.5, "reason": "unknown_node" }, "tier": "publish" })
        );
    }
}

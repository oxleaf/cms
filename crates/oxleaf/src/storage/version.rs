//! The version token (docs/spec/storage.md 2.4).

use std::fmt;

/// The version of a working draft (and of an asset and a user). It starts at 1 and grows by 1
/// with every committed write to the thing it belongs to. It implements no ordering: clients
/// compare for equality only. Stored as `bigint`; its JSON form is a number.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Version(u64);

impl Version {
    /// 1: the version of a working draft when its localization is created.
    pub const FIRST: Version = Version(1);

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The version with this number; `None` for 0 and for numbers above `i64::MAX`.
    #[must_use]
    pub const fn new(value: u64) -> Option<Version> {
        if value == 0 || value > i64::MAX as u64 {
            None
        } else {
            Some(Version(value))
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// A JSON number.
impl serde::Serialize for Version {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0)
    }
}

/// A JSON number from 1 to `i64::MAX`.
impl<'de> serde::Deserialize<'de> for Version {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Version, D::Error> {
        let value = u64::deserialize(deserializer)?;
        Version::new(value).ok_or_else(|| {
            serde::de::Error::custom(format!("{value} is not a version (1 to 2^63 - 1)"))
        })
    }
}

/// `{ "type": "integer", "minimum": 1 }` (docs/spec/actions.md 5.1), inline.
impl schemars::JsonSchema for Version {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Version".into()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        "oxleaf::storage::Version".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "integer", "minimum": 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_a_positive_63_bit_number() {
        assert_eq!(Version::new(0), None);
        assert_eq!(Version::new(1), Some(Version::FIRST));
        assert_eq!(
            Version::new(i64::MAX as u64).map(Version::get),
            Some(i64::MAX as u64)
        );
        assert_eq!(Version::new(i64::MAX as u64 + 1), None);
        assert_eq!(
            serde_json::to_string(&Version::FIRST).expect("serializes"),
            "1"
        );
        assert_eq!(
            serde_json::from_str::<Version>("7").expect("reads"),
            Version::new(7).expect("a version")
        );
        assert!(serde_json::from_str::<Version>("0").is_err());
    }
}

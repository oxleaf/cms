//! Field paths: the position of a value in a document.

use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The position of a value in a document: segments joined by `.`.
///
/// | Position | Path |
/// |---|---|
/// | The document as a whole | the empty string |
/// | A top-level field | its handle: `title` |
/// | A field of an embedded struct | `seo.meta_title` |
/// | A block or a list item | the field's path, then its `_uid` |
/// | A field of a block or list item | the item's path, then the handle |
///
/// A field handle never contains `.` and a `_uid` never contains `.`, so a path parses without
/// the description. A `FieldPath` holds any string: a problem about an input member outside the
/// document has a path that starts with `@` (`@slug`). It reads, writes, serializes and
/// deserializes as its string form.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FieldPath(String);

impl FieldPath {
    /// The empty path: the document as a whole.
    #[must_use]
    pub fn root() -> FieldPath {
        FieldPath(String::new())
    }

    /// The segments in order; none for the empty path.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('.').filter(|_| !self.0.is_empty())
    }

    /// The path one level below: `segment` appended with a `.`, or `segment` alone below the
    /// empty path.
    #[must_use]
    pub fn child(&self, segment: &str) -> FieldPath {
        if self.0.is_empty() {
            FieldPath(segment.to_owned())
        } else {
            FieldPath(format!("{}.{segment}", self.0))
        }
    }

    /// The string form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True for the empty path.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FieldPath({:?})", self.0)
    }
}

/// Every string is a field path.
impl FromStr for FieldPath {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<FieldPath, Infallible> {
        Ok(FieldPath(text.to_owned()))
    }
}

impl From<&str> for FieldPath {
    fn from(text: &str) -> FieldPath {
        FieldPath(text.to_owned())
    }
}

impl From<String> for FieldPath {
    fn from(text: String) -> FieldPath {
        FieldPath(text)
    }
}

impl Serialize for FieldPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// `{ "type": "string" }`, inline.
impl schemars::JsonSchema for FieldPath {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "FieldPath".into()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        "oxleaf::schema::FieldPath".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string" })
    }
}

impl<'de> Deserialize<'de> for FieldPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FieldPath, D::Error> {
        String::deserialize(deserializer).map(FieldPath)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_path_has_no_segments() {
        assert_eq!(FieldPath::root().segments().count(), 0);
        assert_eq!(FieldPath::root().child("title").as_str(), "title");
        assert!(FieldPath::root().is_root());
    }

    #[test]
    fn a_child_is_joined_with_a_dot() {
        let path = FieldPath::from("blocks").child("c0000000-0000-4000-8000-000000000001");
        assert_eq!(
            path.child("text").segments().collect::<Vec<_>>(),
            ["blocks", "c0000000-0000-4000-8000-000000000001", "text"]
        );
    }
}

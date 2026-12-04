//! Identifier newtypes over a UUID (docs/spec/architecture.md 4.1, 5.14).
//!
//! An identifier is written as 36 lowercase characters with hyphens in JSON, URLs, CLI input and
//! logs. The storage slice adds the other identifiers and what storage needs of them.

use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

/// Parses the hyphenated form of a UUID (36 characters, any letter case).
pub(crate) fn parse_uuid(text: &str) -> Option<Uuid> {
    if text.len() != 36 {
        return None;
    }
    Uuid::try_parse(text).ok()
}

/// The text is not a UUID in its hyphenated form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ParseIdError;

impl fmt::Display for ParseIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a UUID of 36 characters with hyphens")
    }
}

impl std::error::Error for ParseIdError {}

macro_rules! identifier {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Uuid);

        impl $name {
            #[must_use]
            pub const fn new(uuid: Uuid) -> $name {
                $name(uuid)
            }

            #[must_use]
            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }

            /// The identifier in a text of 36 characters with hyphens, in any letter case.
            #[must_use]
            pub fn parse(text: &str) -> Option<$name> {
                parse_uuid(text).map($name)
            }
        }

        impl From<Uuid> for $name {
            fn from(uuid: Uuid) -> $name {
                $name(uuid)
            }
        }

        impl FromStr for $name {
            type Err = ParseIdError;

            fn from_str(text: &str) -> Result<$name, ParseIdError> {
                $name::parse(text).ok_or(ParseIdError)
            }
        }

        /// 36 lowercase characters with hyphens.
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0.hyphenated(), f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0.hyphenated())
            }
        }
    };
}

identifier! {
    /// The identifier of a leaf, the same on every site of its group.
    LeafId
}

identifier! {
    /// The identifier of an asset.
    AssetId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identifier_is_36_lowercase_characters() {
        let id = LeafId::parse("9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10").expect("a UUID");

        assert_eq!(id.to_string(), "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10");
        assert_eq!("9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10".parse(), Ok(id));
        assert_eq!(
            format!("{:?}", AssetId::new(id.as_uuid())),
            "AssetId(9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10)"
        );
    }

    #[test]
    fn only_the_hyphenated_form_parses() {
        for text in [
            "9b2c7c1e5a0d4a538f0e2f3f1c6f7a10",
            "{9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10}",
            "person-1",
            "",
        ] {
            assert_eq!(LeafId::parse(text), None, "{text}");
        }
    }
}

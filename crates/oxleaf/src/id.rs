//! Identifier newtypes over a UUID (docs/spec/storage.md 2.3, architecture.md 4.1, 5.14).
//!
//! An identifier is written as 36 lowercase characters with hyphens in JSON, URLs, CLI input and
//! logs. The seven types share one API. They deliberately implement neither `Ord` nor
//! `PartialOrd`: no ordering depends on an identifier.

use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

/// Parses the hyphenated form of a UUID (36 characters, any letter case), nil included. The
/// `_uid` of a block or list item uses the same test (docs/spec/content-model.md 5.4).
pub(crate) fn parse_uuid(text: &str) -> Option<Uuid> {
    if text.len() != 36 {
        return None;
    }
    Uuid::try_parse(text).ok()
}

/// Why a text or 16 bytes are not an identifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IdError {
    /// Not the hyphenated 36-character form of a UUID.
    Malformed,
    /// The nil UUID, which is never assigned.
    Nil,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IdError::Malformed => "not a UUID of 36 characters with hyphens",
            IdError::Nil => "the nil UUID is not an identifier",
        })
    }
}

impl std::error::Error for IdError {}

macro_rules! identifier {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name(Uuid);

        impl $name {
            /// A new random identifier (version 4); never nil.
            #[must_use]
            #[allow(
                clippy::new_without_default,
                reason = "a random identifier is not a default value"
            )]
            pub fn new() -> $name {
                $name(Uuid::new_v4())
            }

            /// The identifier with these 16 bytes.
            ///
            /// # Errors
            ///
            /// `IdError::Nil` for 16 zero bytes.
            pub fn from_bytes(bytes: [u8; 16]) -> Result<$name, IdError> {
                $name::from_uuid(Uuid::from_bytes(bytes))
            }

            /// The 16 bytes of the identifier.
            #[must_use]
            pub fn as_bytes(&self) -> [u8; 16] {
                *self.0.as_bytes()
            }

            /// The identifier of a UUID.
            ///
            /// # Errors
            ///
            /// `IdError::Nil` for the nil UUID.
            pub fn from_uuid(uuid: Uuid) -> Result<$name, IdError> {
                if uuid.is_nil() {
                    Err(IdError::Nil)
                } else {
                    Ok($name(uuid))
                }
            }

            /// The identifier as a UUID.
            #[must_use]
            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        /// Exactly the hyphenated 36-character form, in upper or lower case. Every other form
        /// (32 digits, braces, a `urn:uuid:` prefix, white space) is `IdError::Malformed`; the
        /// nil UUID is `IdError::Nil`.
        impl FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<$name, IdError> {
                parse_uuid(text)
                    .ok_or(IdError::Malformed)
                    .and_then($name::from_uuid)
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

        /// A JSON string in the `Display` form.
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        /// A JSON string, read by the `FromStr` rules.
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<$name, D::Error> {
                let text = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }

        /// Binds as a UUID: native on Postgres, the `Display` form on SQLite (docs/spec/storage.md
        /// 2.3).
        impl From<$name> for ::laravel::db::Value<'_> {
            fn from(id: $name) -> Self {
                ::laravel::db::Value::Uuid(Some(id.0))
            }
        }

        impl From<&$name> for ::laravel::db::Value<'_> {
            fn from(id: &$name) -> Self {
                ::laravel::db::Value::Uuid(Some(id.0))
            }
        }

        /// `None` binds as a `NULL` of the type `uuid`.
        impl ::laravel::db::Nullable for $name {
            fn null() -> ::laravel::db::Value<'static> {
                ::laravel::db::Value::Uuid(None)
            }
        }

        /// Decodes a `uuid` column; the nil UUID is a decode error, so no nil identifier enters
        /// Oxleaf from a row (docs/spec/storage.md 2.3).
        impl ::laravel::db::Decode for $name {
            fn decode(row: &::laravel::db::AnyRow, index: usize) -> ::laravel::Result<Self> {
                let uuid = <Uuid as ::laravel::db::Decode>::decode(row, index)?;
                $name::from_uuid(uuid).map_err(|error| ::laravel::Error::msg(error.to_string()))
            }
        }

        /// The key of a crate-private model (docs/spec/editorial-access.md 11.1): a create sets
        /// it, because Oxleaf assigns its identifiers itself. Like a `Uuid` key, it has no
        /// `max` or `min` on Postgres.
        impl ::laravel::model::ModelKey for $name {
            const AGGREGATES: bool = false;

            fn source() -> ::laravel::model::KeySource<Self> {
                ::laravel::model::KeySource::Input
            }
        }

        /// A route parameter in its 36-character form; `#[model]` asks it of a model's key.
        impl ::laravel::url::RouteParam for $name {
            fn to_route_param(&self) -> String {
                self.to_string()
            }
        }

        /// `{ "type": "string", "format": "uuid" }` (docs/spec/actions.md 5.1), inline.
        impl ::schemars::JsonSchema for $name {
            fn inline_schema() -> bool {
                true
            }

            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($name).into()
            }

            fn schema_id() -> std::borrow::Cow<'static, str> {
                concat!(module_path!(), "::", stringify!($name)).into()
            }

            fn json_schema(_: &mut ::schemars::SchemaGenerator) -> ::schemars::Schema {
                ::schemars::json_schema!({ "type": "string", "format": "uuid" })
            }
        }
    };
}

/// The same API for an identifier that another module owns (`oxleaf::auth::SessionId`). The
/// invoking module imports what the expansion names: `std::fmt`, `std::str::FromStr`,
/// `uuid::Uuid`, `crate::id::IdError` and `crate::id::parse_uuid`.
pub(crate) use identifier;

identifier! {
    /// The identifier of a leaf, the same on every site of its group.
    LeafId
}

identifier! {
    /// The identifier of an asset.
    AssetId
}

identifier! {
    /// The identifier of an admin user.
    UserId
}

identifier! {
    /// The identifier of an agent token.
    TokenId
}

identifier! {
    /// The identifier of a revision.
    RevisionId
}

identifier! {
    /// The identifier of a redirect.
    RedirectId
}

identifier! {
    /// The identifier of a role assignment.
    AssignmentId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identifier_is_36_lowercase_characters() {
        let id: LeafId = "9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10"
            .parse()
            .expect("a UUID");

        assert_eq!(id.to_string(), "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10");
        assert_eq!("9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10".parse(), Ok(id));
        assert_eq!(
            format!("{:?}", AssetId::from_bytes(id.as_bytes()).expect("not nil")),
            "AssetId(9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10)"
        );
    }

    #[test]
    fn only_the_hyphenated_form_parses() {
        for text in [
            "9b2c7c1e5a0d4a538f0e2f3f1c6f7a10",
            "{9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10}",
            "urn:uuid:9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10",
            "person-1",
            "",
        ] {
            assert_eq!(text.parse::<LeafId>(), Err(IdError::Malformed), "{text}");
        }
    }

    #[test]
    fn the_nil_uuid_is_no_identifier() {
        assert_eq!(UserId::from_bytes([0; 16]), Err(IdError::Nil));
        assert_eq!(TokenId::from_uuid(Uuid::nil()), Err(IdError::Nil));
        assert_eq!(
            "00000000-0000-0000-0000-000000000000".parse::<RevisionId>(),
            Err(IdError::Nil)
        );
    }

    #[test]
    fn a_new_identifier_is_random_version_4() {
        let first = RedirectId::new();
        let second = RedirectId::new();

        assert_ne!(first, second);
        assert_eq!(first.as_uuid().get_version_num(), 4);
        assert!(!AssignmentId::new().as_uuid().is_nil());
    }

    #[test]
    fn serde_uses_the_display_and_from_str_forms() {
        let id: LeafId = "5D3F6A1E-0C4B-4D55-9B7E-0F6A2C1D9E10"
            .parse()
            .expect("a UUID");

        let json = serde_json::to_string(&id).expect("serializes");
        assert_eq!(json, r#""5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10""#);
        assert_eq!(serde_json::from_str::<LeafId>(&json).expect("reads"), id);
        assert!(serde_json::from_str::<LeafId>(r#""5d3f6a1e0c4b4d559b7e0f6a2c1d9e10""#).is_err());
        assert!(
            serde_json::from_str::<LeafId>(r#""00000000-0000-0000-0000-000000000000""#).is_err()
        );
    }
}

//! The enumerations of a user (docs/spec/editorial-access.md 11.1): admin language, theme and
//! status, each with its lowercase wire form, the text its column stores.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::UnknownWireForm;

macro_rules! wire_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$variant_doc:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
        #[serde(rename_all = "lowercase")]
        pub enum $name {
            $($(#[$variant_doc])* $variant),+
        }

        impl $name {
            /// Every value, in the order of editorial-access.md 11.1.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The wire form, also the stored text.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $wire),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownWireForm;

            fn from_str(text: &str) -> Result<$name, UnknownWireForm> {
                match text {
                    $($wire => Ok($name::$variant),)+
                    _ => Err(UnknownWireForm(text.to_owned())),
                }
            }
        }
    };
}

wire_enum! {
    /// The language of the admin for a user: `en` or `nl`. `en` when an input leaves it out.
    #[derive(Default)]
    AdminLanguage {
        #[default]
        En => "en",
        Nl => "nl",
    }
}

wire_enum! {
    /// The colour theme of the admin for a user: `system` (the default), `light` or `dark`.
    #[derive(Default)]
    Theme {
        #[default]
        System => "system",
        Light => "light",
        Dark => "dark",
    }
}

wire_enum! {
    /// Where a user stands (editorial-access.md 11.6): `invited` (no password yet), `active` or
    /// `deactivated`. Only an `active` user signs in.
    UserStatus {
        Invited => "invited",
        Active => "active",
        Deactivated => "deactivated",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_forms_are_lowercase_and_read_back() {
        for (language, wire) in [(AdminLanguage::En, "en"), (AdminLanguage::Nl, "nl")] {
            assert_eq!(language.as_str(), wire);
            assert_eq!(wire.parse::<AdminLanguage>(), Ok(language));
            assert_eq!(
                serde_json::to_value(language).expect("serializes"),
                serde_json::Value::from(wire)
            );
        }
        for (theme, wire) in [
            (Theme::System, "system"),
            (Theme::Light, "light"),
            (Theme::Dark, "dark"),
        ] {
            assert_eq!(theme.to_string(), wire);
            assert_eq!(wire.parse::<Theme>(), Ok(theme));
        }
        for (status, wire) in [
            (UserStatus::Invited, "invited"),
            (UserStatus::Active, "active"),
            (UserStatus::Deactivated, "deactivated"),
        ] {
            assert_eq!(status.as_str(), wire);
            assert_eq!(wire.parse::<UserStatus>(), Ok(status));
        }
        assert_eq!(AdminLanguage::default(), AdminLanguage::En);
        assert_eq!(Theme::default(), Theme::System);
        assert!("de".parse::<AdminLanguage>().is_err());
        assert!("Active".parse::<UserStatus>().is_err());
    }
}

//! The events of the actions and system operations.
//!
//! Each event is a public struct named after what happened, with a public `meta`
//! ([`EventMeta`](super::EventMeta)) and one public field per payload member. It implements
//! [`ContentEvent`](super::ContentEvent) and derives the framework's `Event` and `Queueable`, so an
//! app listens to one on the framework's event bus by its type, inline or on a queue worker:
//!
//! ```ignore
//! #[listener(queued)]
//! pub async fn purge_cache(event: Event<oxleaf::action::events::LeafUpdated>) -> laravel::Result<()> {
//!     // purge a cache, call a webhook, …
//! }
//! ```
//!
//! A queued listener's job stores the event's `serde` form: `meta` and the payload fields under
//! their names. That form is a compatibility contract: a payload field added later carries
//! `#[serde(default)]`, and a renamed one keeps its old name with `#[serde(alias = "…")]`.
//!
//! An event arrives with its action. So far: the events of the user and account actions, each with
//! the user it is about, and of the token actions, each with the token and its owner.

use crate::id::{TokenId, UserId};

/// Declares an event: a public struct with `meta` and the payload fields that derives the
/// framework's `Event` and `Queueable` and `serde`'s traits, and its [`ContentEvent`]
/// implementation whose JSON form is a flat object (`event`, the meta members, then the payload
/// fields in declaration order, each in its `serde` form).
///
/// [`ContentEvent`]: super::ContentEvent
macro_rules! event {
    (
        $(#[$doc:meta])*
        $name:ident {
            $($(#[$field_doc:meta])* $field:ident: $type:ty,)*
        }
    ) => {
        $(#[$doc])*
        #[derive(
            Clone,
            Debug,
            PartialEq,
            ::serde::Serialize,
            ::serde::Deserialize,
            ::laravel::event::Event,
            ::laravel::queue::Queueable,
        )]
        pub struct $name {
            pub meta: $crate::action::EventMeta,
            $($(#[$field_doc])* pub $field: $type,)*
        }

        impl $crate::action::ContentEvent for $name {
            fn name(&self) -> &'static str {
                stringify!($name)
            }

            fn meta(&self) -> &$crate::action::EventMeta {
                &self.meta
            }

            fn to_json(&self) -> ::serde_json::Value {
                #[allow(unused_mut, reason = "an event may have no payload")]
                let mut payload = ::serde_json::Map::new();
                $(
                    payload.insert(
                        stringify!($field).to_owned(),
                        ::serde_json::to_value(&self.$field).unwrap_or(::serde_json::Value::Null),
                    );
                )*
                self.meta.json(stringify!($name), ::serde_json::Value::Object(payload))
            }
        }
    };
}

/// The macro by path, for the unit tests of `event.rs`; the events themselves are declared here.
#[cfg(test)]
pub(crate) use event;

event! {
    /// `InviteUser` invited a user.
    UserInvited {
        /// The invited user.
        user: UserId,
    }
}

event! {
    /// `ResendInvitation` mailed a new invitation.
    InvitationResent {
        /// The invited user.
        user: UserId,
    }
}

event! {
    /// `UpdateUser` changed a user's name, admin language or role assignments.
    UserUpdated {
        /// The changed user.
        user: UserId,
    }
}

event! {
    /// `DeactivateUser` deactivated a user.
    UserDeactivated {
        /// The deactivated user.
        user: UserId,
    }
}

event! {
    /// `ReactivateUser` reactivated a user.
    UserReactivated {
        /// The reactivated user.
        user: UserId,
    }
}

event! {
    /// `UpdateAccount` changed the acting user's name, admin language or theme.
    AccountUpdated {
        /// The acting user.
        user: UserId,
    }
}

event! {
    /// `ChangePassword` replaced the acting user's password. The event carries no password.
    PasswordChanged {
        /// The acting user.
        user: UserId,
    }
}

event! {
    /// `CreateToken` created an agent token. The event carries no secret.
    TokenCreated {
        /// The new token.
        token: TokenId,
        /// The token's owner.
        user: UserId,
    }
}

event! {
    /// `RevokeToken` deleted an agent token.
    TokenRevoked {
        /// The revoked token.
        token: TokenId,
        /// The token's owner.
        user: UserId,
    }
}

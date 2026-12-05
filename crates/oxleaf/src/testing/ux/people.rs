//! The people of the UX fixture as the seed's stamps name them (docs/spec/admin-ux.md 4.8 and
//! 4.9): the symbolic name and the display name of every user, and of the content agent its
//! token name and owner.
//!
//! A stamp takes a user's name from `oxleaf_users` and a token's names from the token store
//! (docs/spec/harness.md 7.2: "every `Stamp` a seed writes carries the `StampNames` of its
//! actor"). This table names a user without a row (a test schema that seeds as a user of the UX
//! fixture without provisioning it), and the content agent without a token row.

/// The eight users of admin-ux.md 4.8: (symbolic name, name).
pub(crate) const USERS: [(&str, &str); 8] = [
    ("user.ada", "Ada Admin"),
    ("user.paula", "Paula Publisher"),
    ("user.eddie", "Eddie Editor"),
    ("user.tess", "Tess Translator"),
    ("user.bob", "Bob Brand"),
    ("user.ivy", "Ivy Invited"),
    ("user.dirk", "Dirk Deactivated"),
    ("user.nora", "Nora News"),
];

/// The agent token of admin-ux.md 4.9: (symbolic name, token name, owner's symbolic name).
pub(crate) const TOKENS: [(&str, &str, &str); 1] =
    [("token.contentAgent", "Content agent", "user.paula")];

/// The name of a user of the table.
pub(crate) fn user_name(user: &str) -> Option<&'static str> {
    USERS
        .iter()
        .find(|(name, _)| *name == user)
        .map(|(_, display)| *display)
}

/// The token name and the owner of a token of the table.
pub(crate) fn token(token: &str) -> Option<(&'static str, &'static str)> {
    TOKENS
        .iter()
        .find(|(name, _, _)| *name == token)
        .map(|(_, label, owner)| (*label, *owner))
}

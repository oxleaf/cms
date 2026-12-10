//! The site C fixture's own checks, one module per AC prefix in `tests/ac/<prefix in lower case>.rs`.
//! They use Oxleaf's test kit with this app's registration.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`.

/// The admin on site C, for what the UX fixture has no example of.
#[path = "ac/admin.rs"]
mod admin;
#[path = "ac/fixt.rs"]
mod fixt;
#[path = "ac/schema.rs"]
mod schema;
/// The apps the checks build and what they read from them.
#[path = "ac/support.rs"]
mod support;

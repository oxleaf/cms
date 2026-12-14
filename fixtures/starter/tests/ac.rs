//! The starter kit's own checks, one module per AC prefix in `tests/ac/<prefix in lower case>.rs`.
//! They use Oxleaf's test kit and are not part of the template; `tests/site.rs` is.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`.

#[path = "ac/cache.rs"]
mod cache;
#[path = "ac/fixt.rs"]
mod fixt;
#[path = "ac/harn.rs"]
mod harn;
#[path = "ac/hosting.rs"]
mod hosting;
#[path = "ac/inertia.rs"]
mod inertia;
#[path = "ac/schema.rs"]
mod schema;
#[path = "ac/starter.rs"]
mod starter;
/// The apps the checks build and what they read from them.
#[path = "ac/support.rs"]
mod support;

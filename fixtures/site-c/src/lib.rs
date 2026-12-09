//! Fixture app: a 4-site, two-brand content model rendered with minijinja templates.
//!
//! The binary only runs the application of [`app`]; tests use this library.

pub mod app;
pub mod model;
pub mod oxleaf;
#[cfg(feature = "testing")]
pub mod seed;

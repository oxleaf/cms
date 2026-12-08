//! The renderer adapters of the cargo features `inertia` and `minijinja`, and what the test kit
//! sets for them.

/// The variable that switches Inertia's server-side rendering, off for a fixture app's binary that
/// the test kit runs: the fallback of the framework's test configuration.
#[cfg(feature = "testing")]
pub(crate) const SSR_TEST_FALLBACK: (&str, &str) = ("INERTIA_SSR", "false");

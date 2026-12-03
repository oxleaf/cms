//! Oxleaf: a lightweight, agent-first CMS for Laravel Rust.
//!
//! A site is a Laravel Rust app that depends on this crate. It describes its content model,
//! sites, panels, roles and transforms in one function in `src/oxleaf.rs` and hands that function
//! to [`OxleafServiceProvider`]:
//!
//! ```ignore
//! // src/oxleaf.rs
//! use oxleaf::prelude::*;
//!
//! pub fn configure(ox: &mut Oxleaf) {
//!     // content types, site groups, panels, roles, transforms, the renderer
//! }
//! ```
//!
//! The module map is docs/spec/architecture.md 1.2. Each module arrives with the build slice
//! that owns it.

pub mod clock;
pub mod install;
pub mod prelude;
#[cfg(feature = "testing")]
pub mod testing;

pub use install::OxleafServiceProvider;
// The macros of `oxleaf-macros`; sites never depend on that crate directly.
#[expect(
    unused_imports,
    reason = "oxleaf-macros exports nothing yet; remove this attribute with its first macro"
)]
pub use oxleaf_macros::*;

/// What a site registers: the value `configure` in `src/oxleaf.rs` receives.
///
/// Everything registered on it is fixed at boot; nothing in the admin, the CLI or MCP changes it
/// at runtime. The registration methods (`content_type`, `site_group`, `role`, `transform`,
/// `renderer`, …) arrive with the modules that own them.
#[derive(Debug)]
pub struct Oxleaf {
    /// Only `OxleafServiceProvider` creates the value.
    _private: (),
}

impl Oxleaf {
    pub(crate) fn new() -> Self {
        Self { _private: () }
    }
}

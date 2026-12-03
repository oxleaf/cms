//! What a site's `src/oxleaf.rs` needs (docs/spec/architecture.md section 2):
//!
//! ```ignore
//! use oxleaf::prelude::*;
//! ```
//!
//! Each module adds its registration types (`Panel`, `Role`, `Transform`, …) here when it arrives.

pub use crate::Oxleaf;

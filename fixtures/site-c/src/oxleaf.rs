//! The registration of this site: content types, site groups, panels, roles, transforms and the
//! renderer. Until the app gets its content and its renderer, a test build renders with the test
//! kit's renderer, whose pages are the props as JSON.

use oxleaf::prelude::*;

pub fn configure(ox: &mut Oxleaf) {
    #[cfg(feature = "testing")]
    ox.renderer(oxleaf::testing::PropsJsonRenderer::new());
    #[cfg(not(feature = "testing"))]
    let _ = ox;
}

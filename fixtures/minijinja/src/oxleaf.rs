//! The registration of this site: content types, site groups, panels, roles, transforms, the
//! extension `Shop` and the renderer. Until the app gets its content and its renderer, a test
//! build renders with the test kit's renderer, whose pages are the props as JSON.

use oxleaf::prelude::*;

pub fn configure(ox: &mut Oxleaf) {
    ox.extension::<fixture_extension::Shop>();
    #[cfg(feature = "testing")]
    ox.renderer(oxleaf::testing::PropsJsonRenderer::new())
        .layout_leaf("main_menu", "/_data/main-menu")
        .layout_leaf("settings", "/_data/settings")
        .not_found_page("not-found");
}

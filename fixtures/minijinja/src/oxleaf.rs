//! The registration of this site: the UX fixture's content types, site groups, panels, roles and
//! transforms, the extension `Shop`, and the minijinja adapter, which renders the views under
//! `resources/views`.

use oxleaf::prelude::*;

pub fn configure(ox: &mut Oxleaf) {
    #[cfg(feature = "testing")]
    oxleaf::testing::ux::configure(ox);
    ox.extension::<fixture_extension::Shop>();
    ox.renderer(oxleaf::render::minijinja::renderer())
        .layout_leaf("main_menu", "/_data/main-menu")
        .layout_leaf("settings", "/_data/settings")
        .not_found_page("not-found");
}

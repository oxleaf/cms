//! The registration of this site: the UX fixture's content types, site groups, panels, roles and
//! transforms, rendered with the Inertia adapter by the React pages under `resources/js/pages`.

use oxleaf::prelude::*;

pub fn configure(ox: &mut Oxleaf) {
    oxleaf::testing::ux::configure(ox);
    ox.renderer(oxleaf::render::inertia::renderer())
        .layout_leaf("main_menu", "/_data/main-menu")
        .layout_leaf("settings", "/_data/settings")
        .not_found_page("NotFound");
}

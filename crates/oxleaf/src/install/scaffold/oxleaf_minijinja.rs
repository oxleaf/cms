//! The registration of this site: its content model, its site, its panel, its roles and its
//! renderer. Oxleaf reads it once at boot; change it as the site grows.

use oxleaf::prelude::*;

/// A page: a title, blocks and the SEO fields.
#[derive(ContentType)]
#[content_type(children(Page))]
pub struct Page {
    #[field(required, max = 120)]
    pub title: String,
    pub blocks: Blocks<PageBlock>,
    pub seo: Seo,
}

/// The blocks a page can hold.
#[derive(BlockSet)]
pub enum PageBlock {
    Text(Text),
}

/// Formatted text.
#[derive(Block)]
#[block(icon = "text")]
pub struct Text {
    #[field(required)]
    pub body: RichText,
}

/// Registers the content model, the site, the panel, the roles and the renderer.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.site_group("main", |group| {
        group.name("Website");
        group.site("main", |site| site.name("Website").locale("en")); // oxleaf:install site
        group.panels("Content", [Panel::tree("Pages").from("/")]);
    });
    for role in Role::defaults() {
        ox.role(role);
    }
    ox.renderer(oxleaf::render::minijinja::renderer());
}

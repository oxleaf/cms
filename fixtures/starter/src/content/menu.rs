use oxleaf::prelude::*;

/// A menu: content without a page of its own, shown on every page and previewed on the home page.
#[derive(ContentType)]
#[content_type(non_routable, preview = "/")]
#[label(en = "Menu", nl = "Menu")]
pub struct Menu {
    #[field(max = 8)]
    pub items: List<MenuItem>,
}

/// One item of a menu.
#[derive(FieldGroup)]
pub struct MenuItem {
    #[field(required, max = 40)]
    pub label: String,
    #[field(required)]
    pub link: Option<Link>,
}

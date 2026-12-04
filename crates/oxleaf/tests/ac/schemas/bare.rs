//! A content type that derives `ContentType` and nothing else (AC-SCHEMA-65): no `Serialize`,
//! `Deserialize`, `Default` or `Clone`. Registered in an app with one site group and one site,
//! and the default role `admin`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Bare {
    pub title: String,
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Bare>();
    ox.site_group("main", |group| {
        group.site("main-en", |site| site.locale("en"));
    });
    super::admin_role(ox);
}

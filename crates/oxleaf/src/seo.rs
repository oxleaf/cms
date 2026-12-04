//! The built-in `Seo` field group (docs/spec/delivery.md 15.1).

use crate::id::AssetId;

/// The SEO fields a content type opts into by embedding the group (`pub seo: Seo`). To the
/// schema it is a field group like any other, with the handle `seo`.
#[derive(oxleaf_macros::FieldGroup, Clone, PartialEq, Eq, Debug)]
#[label(en = "SEO")]
pub struct Seo {
    #[field(max = 60)]
    pub meta_title: String,
    #[field(multiline, max = 160)]
    pub meta_description: String,
    #[field(accept(image))]
    #[label(en = "OG image", nl = "Deelafbeelding")]
    pub og_image: Option<AssetId>,
    #[field(default = false)]
    #[label(en = "Hide from search engines", nl = "Verbergen voor zoekmachines")]
    pub no_index: bool,
}

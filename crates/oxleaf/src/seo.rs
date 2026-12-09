//! The built-in `Seo` field group.

use crate::id::AssetId;

/// The SEO fields a content type opts into by embedding the group (`pub seo: Seo`). To the
/// schema it is a field group like any other, with the handle `seo`.
#[derive(oxleaf_macros::FieldGroup, Clone, PartialEq, Eq, Debug)]
#[label(en = "SEO")]
pub struct Seo {
    /// The page title for search engines and sharing, at most 60 characters; when empty, the
    /// leaf's title is used.
    #[field(max = 60)]
    pub meta_title: String,
    /// The page description for search engines and sharing, at most 160 characters; empty for
    /// none.
    #[field(multiline, max = 160)]
    pub meta_description: String,
    /// The image shown when the page is shared; `None` for none.
    #[field(accept(image))]
    #[label(en = "OG image", nl = "Deelafbeelding")]
    pub og_image: Option<AssetId>,
    /// Whether search engines must not index the page: its robots rule becomes `noindex`.
    #[field(default = false)]
    #[label(en = "Hide from search engines", nl = "Verbergen voor zoekmachines")]
    pub no_index: bool,
}

//! The SEO members of a page and its head tags: [`derive_seo`] gives the [`SeoProps`] of a page
//! from its title, URL and first `Seo` field, and [`SeoProps::head`] turns them into the
//! framework's head, which the site handler merges for every page.

use laravel::head::{Head, OgImage as HeadImage, OgType, Robots, TwitterCard};
use serde_json::Value;

use super::props::{Alternate, AssetRef, OgImage, PropMap, PropValue, SeoProps};
use crate::asset::AssetKind;

/// The robots rule of a page that search engines must not index.
pub(super) const NO_INDEX: &str = "noindex";

/// What the SEO members of a page are derived from.
#[derive(Clone, Copy, Debug)]
pub struct SeoInput<'a> {
    /// The leaf's title.
    pub title: &'a str,
    /// The leaf's absolute URL; `None` for a non-routable leaf.
    pub canonical: Option<&'a str>,
    /// Whether the props are preview props.
    pub preview: bool,
    /// The mapped value of the content type's first `Seo` field; `None` when it has none.
    pub seo: Option<&'a PropMap>,
    /// The transform the sharing image uses when the image has it.
    pub og_image_transform: Option<&'a str>,
    /// The origin of the site, put in front of a sharing image URL that starts with `/`.
    pub site_origin: &'a str,
}

/// The SEO members of a page.
///
/// The title is the meta title without surrounding whitespace when that is not empty, else the
/// leaf's title; the description is the meta description, trimmed the same way, or `None`. The
/// canonical URL is the leaf's URL. The robots rule is `"noindex"` when the `Seo` field hides the
/// page from search engines or the props are preview props. The sharing image comes from an image
/// asset: the given transform when the asset has it, else the original, with the asset's alt text;
/// a URL that starts with `/` gets the site's origin in front.
#[must_use]
pub fn derive_seo(input: SeoInput<'_>) -> SeoProps {
    let text = |key: &str| {
        input
            .seo
            .and_then(|fields| match fields.get(key) {
                Some(PropValue::Plain(Value::String(text))) => Some(text.trim()),
                _ => None,
            })
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let no_index = input.seo.is_some_and(|fields| {
        matches!(
            fields.get("no_index"),
            Some(PropValue::Plain(Value::Bool(true)))
        )
    });
    let og_image = input
        .seo
        .and_then(|fields| image_asset(fields.get("og_image")?))
        .filter(|asset| asset.kind == AssetKind::Image)
        .map(|asset| og_image(&asset, input.og_image_transform, input.site_origin));
    SeoProps {
        title: text("meta_title").unwrap_or_else(|| input.title.to_owned()),
        description: text("meta_description"),
        canonical: input.canonical.map(str::to_owned),
        robots: (no_index || input.preview).then(|| NO_INDEX.to_owned()),
        og_image,
    }
}

/// The asset of an asset field: resolved, or in its JSON form (a map read from JSON).
fn image_asset(value: &PropValue) -> Option<AssetRef> {
    match value {
        PropValue::Asset(Some(asset)) => Some(asset.clone()),
        PropValue::Plain(value @ Value::Object(_)) => serde_json::from_value(value.clone()).ok(),
        _ => None,
    }
}

/// The sharing image of an image asset: the transform's file and size when the asset has it,
/// else the original's.
fn og_image(asset: &AssetRef, transform: Option<&str>, site_origin: &str) -> OgImage {
    let (url, width, height) = match transform.and_then(|handle| asset.transforms.get(handle)) {
        Some(transform) => (
            transform.src.clone(),
            Some(transform.width),
            Some(transform.height),
        ),
        None => (asset.url.clone(), asset.width, asset.height),
    };
    let url = if url.starts_with('/') {
        format!("{site_origin}{url}")
    } else {
        url
    };
    OgImage {
        url,
        width,
        height,
        alt: asset.alt.clone(),
    }
}

impl SeoProps {
    /// The head of a page with these SEO values and these alternates.
    ///
    /// The title is exact, so the app's title template adds nothing to it; the description, the
    /// canonical URL (also as `og:url`), the robots rule and the sharing image (with its size when
    /// both sides are known and its alt text when it has one) are set when present. The Open Graph
    /// type is always `website`, and the Twitter card is a large image card with a sharing image,
    /// else a summary. With two or more alternates and no robots rule, every alternate gets an
    /// hreflang link in order, a repeated locale skipped, followed by `x-default` to the first.
    pub fn head(&self, alternates: &[Alternate]) -> Head {
        let mut head = Head::new().exact_title(&self.title);
        if let Some(description) = &self.description {
            head = head.description(description);
        }
        if let Some(canonical) = &self.canonical {
            head = head
                .canonical_url(canonical)
                .meta("og:url", canonical.as_str());
        }
        if self.robots.is_some() {
            head = head.robots([Robots::NoIndex]);
        }
        head = head.og_type(OgType::Website);
        head = match &self.og_image {
            Some(image) => {
                let mut og = HeadImage::new(&image.url);
                if let (Some(width), Some(height)) = (image.width, image.height) {
                    og = og.size(width, height);
                }
                if !image.alt.is_empty() {
                    og = og.alt(&image.alt);
                }
                head.og_image(og)
                    .twitter_card(TwitterCard::SummaryLargeImage)
            }
            None => head.twitter_card(TwitterCard::Summary),
        };
        if alternates.len() >= 2 && self.robots.is_none() {
            let mut locales: Vec<&str> = Vec::with_capacity(alternates.len());
            for alternate in alternates {
                if locales.contains(&alternate.locale.as_str()) {
                    continue;
                }
                locales.push(&alternate.locale);
                head = head.alternate(&alternate.locale, &alternate.url);
            }
            head = head.alternate("x-default", &alternates[0].url);
        }
        head
    }
}

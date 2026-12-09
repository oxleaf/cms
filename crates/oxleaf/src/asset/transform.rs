//! Named image transforms: `Transform`, `Fit`, `OutputFormat`, `Oxleaf::transform` and
//! [`transforms`], fixed at boot.
//!
//! A transform names a size an image is wanted in. Oxleaf generates its derivatives for every
//! transformable image (JPEG, PNG and still WebP) and stores them on the asset disk; the derivative
//! plan and the formats are in `plan`.

use std::task::Poll;

use serde::Serialize;

use super::AssetSettings;

/// The handle of the built-in thumbnail that the admin's grids, lists and pickers show.
pub(crate) const THUMBNAIL: &str = "oxleaf-thumb";

/// How a transform with both a width and a height fits the image into them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Cropped to the aspect ratio width : height around the focal point, then scaled to exactly
    /// that size.
    Cover,
    /// Scaled to fit inside width × height, keeping the aspect ratio; no crop, no padding.
    Contain,
}

impl Fit {
    /// The wire form: `cover` or `contain`.
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Fit::Cover => "cover",
            Fit::Contain => "contain",
        }
    }
}

/// The format a transform asks for. `Auto` picks the formats from the source (lossless sources
/// get lossless WebP and PNG, lossy ones JPEG, lossy ones with alpha PNG).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    /// `auto`: the formats follow from the source image.
    Auto,
    /// `jpeg`: JPEG only.
    Jpeg,
    /// `png`: PNG only.
    Png,
    /// `webp`: WebP only.
    Webp,
}

impl OutputFormat {
    /// The wire form: `auto`, `jpeg`, `png` or `webp`.
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            OutputFormat::Auto => "auto",
            OutputFormat::Jpeg => "jpeg",
            OutputFormat::Png => "png",
            OutputFormat::Webp => "webp",
        }
    }
}

/// A named image transform, registered with `Oxleaf::transform`.
///
/// ```ignore
/// ox.transform(Transform::new("card").width(600).height(400));
/// ox.transform(Transform::new("thumb").width(200).densities([1]).format(OutputFormat::Jpeg));
/// ```
///
/// A width only scales to that width, a height only to that height; with both, `Fit::Cover` (the
/// default) crops around the image's focal point and `Fit::Contain` fits inside. Densities default
/// to 1 and 2; an image is never scaled up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transform {
    pub(crate) handle: &'static str,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) fit: Option<Fit>,
    pub(crate) densities: Vec<u8>,
    pub(crate) format: OutputFormat,
    pub(crate) quality: Option<u8>,
}

impl Transform {
    /// A transform with this handle: lowercase letters, digits and hyphens, starting with a
    /// letter. Handles starting with `oxleaf-` are Oxleaf's.
    #[must_use]
    pub fn new(handle: &'static str) -> Transform {
        Transform {
            handle,
            width: None,
            height: None,
            fit: None,
            densities: vec![1, 2],
            format: OutputFormat::Auto,
            quality: None,
        }
    }

    /// The width in pixels at density 1: from 1 to 4096.
    #[must_use]
    pub fn width(mut self, px: u32) -> Transform {
        self.width = Some(px);
        self
    }

    /// The height in pixels at density 1: from 1 to 4096.
    #[must_use]
    pub fn height(mut self, px: u32) -> Transform {
        self.height = Some(px);
        self
    }

    /// How the image fits a width and a height; only with both. Default [`Fit::Cover`].
    #[must_use]
    pub fn fit(mut self, fit: Fit) -> Transform {
        self.fit = Some(fit);
        self
    }

    /// The pixel densities to generate, each from 1 to 3. Default 1 and 2.
    #[must_use]
    pub fn densities(mut self, densities: impl IntoIterator<Item = u8>) -> Transform {
        self.densities = densities.into_iter().collect();
        self
    }

    /// The output format. Default [`OutputFormat::Auto`].
    #[must_use]
    pub fn format(mut self, format: OutputFormat) -> Transform {
        self.format = format;
        self
    }

    /// The quality of every lossy format the transform generates: from 1 to 100. Default per
    /// format (JPEG 80).
    #[must_use]
    pub fn quality(mut self, quality: u8) -> Transform {
        self.quality = Some(quality);
        self
    }

    /// The handle.
    #[must_use]
    pub fn handle(&self) -> &'static str {
        self.handle
    }

    /// The fit that applies: the declared one, or `Cover` when both a width and a height are set;
    /// `None` without both.
    pub(crate) fn effective_fit(&self) -> Option<Fit> {
        match (self.width, self.height) {
            (Some(_), Some(_)) => Some(self.fit.unwrap_or(Fit::Cover)),
            _ => None,
        }
    }

    /// The built-in thumbnail: `Fit::Contain` in 480 × 480, density 1.
    pub(crate) fn thumbnail() -> Transform {
        Transform::new(THUMBNAIL)
            .width(480)
            .height(480)
            .fit(Fit::Contain)
            .densities([1])
    }

    /// The transform as the member `assets.transforms` of `schema_describe` lists it.
    pub(crate) fn json(&self) -> TransformJson {
        TransformJson {
            handle: self.handle.to_owned(),
            width: self.width,
            height: self.height,
            fit: self.effective_fit(),
            densities: self.densities.clone(),
            format: self.format,
            quality: self.quality,
        }
    }

    /// The problems of one transform, without its prefix.
    fn problems(&self) -> Vec<&'static str> {
        let mut problems = Vec::new();
        if !crate::site::is_type_handle(self.handle) {
            problems.push("is not a valid handle");
        } else if self.handle.starts_with("oxleaf-") {
            problems.push("handles starting with \"oxleaf-\" are reserved");
        }
        if self.width.is_none() && self.height.is_none() {
            problems.push("needs a width or a height");
        }
        if [self.width, self.height]
            .into_iter()
            .flatten()
            .any(|px| !(1..=4096).contains(&px))
        {
            problems.push("width and height must be from 1 to 4096");
        }
        if self.fit.is_some() && (self.width.is_none() || self.height.is_none()) {
            problems.push("fit needs both a width and a height");
        }
        if self.densities.is_empty() || self.densities.iter().any(|d| !(1..=3).contains(d)) {
            problems.push("densities must be from 1 to 3");
        }
        if self.quality.is_some_and(|q| !(1..=100).contains(&q)) {
            problems.push("quality must be from 1 to 100");
        }
        problems
    }
}

/// The registered transforms' problems, one line each as `transform "{handle}": {problem}`.
pub(crate) fn transform_problems(transforms: &[Transform]) -> Vec<String> {
    let mut lines = Vec::new();
    for (at, transform) in transforms.iter().enumerate() {
        let mut problems = transform.problems();
        if transforms[..at]
            .iter()
            .any(|earlier| earlier.handle == transform.handle)
        {
            problems.insert(0, "is registered twice");
        }
        lines.extend(
            problems
                .into_iter()
                .map(|problem| format!("transform \"{}\": {problem}", transform.handle)),
        );
    }
    lines
}

/// One registered transform in the member `assets` of `schema_describe`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TransformJson {
    /// The handle of the transform.
    pub handle: String,
    /// The width in pixels at density 1; `null` when the transform declares no width.
    pub width: Option<u32>,
    /// The height in pixels at density 1; `null` when the transform declares no height.
    pub height: Option<u32>,
    /// `null` unless both a width and a height are declared.
    pub fit: Option<Fit>,
    /// The pixel densities the transform generates, each from 1 to 3.
    pub densities: Vec<u8>,
    /// The output format the transform asks for.
    pub format: OutputFormat,
    /// `null`: the default of each format.
    pub quality: Option<u8>,
}

impl crate::Oxleaf {
    /// A named image transform. Every transformable image gets its derivatives when it is
    /// uploaded.
    ///
    /// ```ignore
    /// ox.transform(Transform::new("card").width(600).height(400));
    /// ```
    pub fn transform(&mut self, transform: Transform) -> &mut Self {
        self.transforms.push(transform);
        self
    }
}

/// The registered transforms of the current app, in registration order, without the built-in
/// thumbnail.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`), or in an
/// app without `OxleafServiceProvider`.
#[must_use]
pub fn transforms() -> Vec<Transform> {
    match crate::install::poll_once(laravel::resolve::<AssetSettings>()) {
        Poll::Ready(Ok(settings)) => settings.transforms.clone(),
        Poll::Ready(Err(error)) => {
            panic!(
                "oxleaf::asset::transforms() found no asset settings; add OxleafServiceProvider to the app: {error}"
            )
        }
        Poll::Pending => {
            panic!("oxleaf::asset::transforms() needs the asset settings as an instance")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems_of(transforms: &[Transform]) -> Vec<String> {
        transform_problems(transforms)
    }

    #[test]
    fn each_rule_has_its_message() {
        assert_eq!(
            problems_of(&[Transform::new("Card").width(600)]),
            ["transform \"Card\": is not a valid handle"]
        );
        assert_eq!(
            problems_of(&[Transform::new("oxleaf-big").width(600)]),
            ["transform \"oxleaf-big\": handles starting with \"oxleaf-\" are reserved"]
        );
        assert_eq!(
            problems_of(&[Transform::new("a").width(1), Transform::new("a").width(2)]),
            ["transform \"a\": is registered twice"]
        );
        assert_eq!(
            problems_of(&[Transform::new("empty")]),
            ["transform \"empty\": needs a width or a height"]
        );
        assert_eq!(
            problems_of(&[
                Transform::new("w").width(4097),
                Transform::new("h").height(0)
            ]),
            [
                "transform \"w\": width and height must be from 1 to 4096",
                "transform \"h\": width and height must be from 1 to 4096"
            ]
        );
        assert_eq!(
            problems_of(&[Transform::new("f").width(100).fit(Fit::Contain)]),
            ["transform \"f\": fit needs both a width and a height"]
        );
        assert_eq!(
            problems_of(&[
                Transform::new("d").width(100).densities([]),
                Transform::new("e").width(1).densities([4])
            ]),
            [
                "transform \"d\": densities must be from 1 to 3",
                "transform \"e\": densities must be from 1 to 3"
            ]
        );
        assert_eq!(
            problems_of(&[Transform::new("q").width(100).quality(0)]),
            ["transform \"q\": quality must be from 1 to 100"]
        );
        assert!(problems_of(&[Transform::new("ok").width(4096)]).is_empty());
        assert!(problems_of(&[Transform::thumbnail()]).len() == 1);
    }

    #[test]
    fn the_json_names_the_fit_only_with_both_sizes() {
        let card = Transform::new("card").width(600).height(400).json();
        assert_eq!(
            serde_json::to_value(card).expect("json"),
            serde_json::json!({
                "handle": "card", "width": 600, "height": 400, "fit": "cover",
                "densities": [1, 2], "format": "auto", "quality": null
            })
        );
        assert_eq!(Transform::new("w").width(300).json().fit, None);
    }
}

//! The derivative plan of an image: which derivatives it should have, in which formats, under which
//! keys. A pure function of the image's stored dimensions, its focal point, its source class and
//! alpha flag, and the registered transforms.
//!
//! The arithmetic is integer only: `round(a / b)` rounds half up, `(2a + b) div (2b)`, so the plan
//! and the keys are the same on every machine.

use sha2::{Digest, Sha256};

use super::FocalPoint;
use super::transform::{Fit, OutputFormat, THUMBNAIL, Transform};

/// The spec handle of an ad-hoc size.
pub(crate) const ADHOC: &str = "x";

/// The version of the pipeline. It changes when a change to the pipeline alters output bytes, and
/// with it every spec hash.
const PIPELINE: &str = "v1";

/// The default quality of JPEG.
const JPEG_QUALITY: u8 = 80;

/// An output format of a derivative: the file format and whether it is lossless.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Encoding {
    /// JPEG through `image`'s encoder.
    Jpeg,
    /// PNG, 8 bits per channel.
    Png,
    /// Lossless WebP.
    WebpLossless,
}

impl Encoding {
    /// The format column: `jpeg`, `png` or `webp`.
    pub(crate) fn format(self) -> &'static str {
        match self {
            Encoding::Jpeg => "jpeg",
            Encoding::Png => "png",
            Encoding::WebpLossless => "webp",
        }
    }

    /// The extension of its keys.
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Encoding::Jpeg => "jpg",
            Encoding::Png => "png",
            Encoding::WebpLossless => "webp",
        }
    }

    /// The media type of its objects.
    pub(crate) fn media_type(self) -> &'static str {
        match self {
            Encoding::Jpeg => "image/jpeg",
            Encoding::Png => "image/png",
            Encoding::WebpLossless => "image/webp",
        }
    }

    pub(crate) fn lossless(self) -> bool {
        !matches!(self, Encoding::Jpeg)
    }

    /// The encoder and its settings, as the spec hash names them.
    fn encoder(self) -> &'static str {
        match self {
            Encoding::Jpeg => "image-jpeg",
            Encoding::Png => "png",
            Encoding::WebpLossless => "webp-ll",
        }
    }

    /// The default quality of a lossy encoding; `None` for a lossless one.
    pub(crate) fn default_quality(self) -> Option<u8> {
        match self {
            Encoding::Jpeg => Some(JPEG_QUALITY),
            Encoding::Png | Encoding::WebpLossless => None,
        }
    }
}

/// What the plan needs to know about an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageFacts {
    /// Display pixels, after the EXIF orientation.
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) focal_point: FocalPoint,
    /// `lossless` (PNG, lossless WebP) or `lossy` (JPEG, lossy WebP).
    pub(crate) lossless: bool,
    pub(crate) has_alpha: bool,
}

/// The formats a transform generates for an image, best first; the last one is the fallback.
pub(crate) fn format_list(format: OutputFormat, facts: &ImageFacts) -> Vec<Encoding> {
    match format {
        OutputFormat::Auto if facts.lossless => vec![Encoding::WebpLossless, Encoding::Png],
        OutputFormat::Auto if facts.has_alpha => vec![Encoding::Png],
        OutputFormat::Auto | OutputFormat::Jpeg => vec![Encoding::Jpeg],
        OutputFormat::Png => vec![Encoding::Png],
        OutputFormat::Webp => vec![Encoding::WebpLossless],
    }
}

/// A rectangle of the source: `x`, `y`, `width`, `height`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Crop {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// The crop rectangle and the output sizes (ascending by width, without duplicates) of one
/// transform on an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub(crate) crop: Crop,
    pub(crate) sizes: Vec<(u32, u32)>,
}

/// `round(a / b)`, half up, on non-negative integers.
fn round(a: u64, b: u64) -> u64 {
    (2 * a + b) / (2 * b)
}

fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The geometry of a transform with the declared `width`, `height`, `fit` and densities on an
/// image of `sw` × `sh` with the focal point `focal`.
pub(crate) fn geometry(transform: &Transform, sw: u32, sh: u32, focal: FocalPoint) -> Geometry {
    let (sw64, sh64) = (u64::from(sw.max(1)), u64::from(sh.max(1)));
    let fit = transform.effective_fit();
    let crop = match (transform.width, transform.height, fit) {
        (Some(w), Some(h), Some(Fit::Cover)) => {
            let (w, h) = (u64::from(w), u64::from(h));
            let (cw, ch) = if sw64 * h >= sh64 * w {
                (sw64.min(round(sh64 * w, h).max(1)), sh64)
            } else {
                (sw64, sh64.min(round(sw64 * h, w).max(1)))
            };
            Crop {
                x: narrow(round((sw64 - cw) * u64::from(focal.x), 100)),
                y: narrow(round((sh64 - ch) * u64::from(focal.y), 100)),
                width: narrow(cw),
                height: narrow(ch),
            }
        }
        _ => Crop {
            x: 0,
            y: 0,
            width: narrow(sw64),
            height: narrow(sh64),
        },
    };
    let by_width = |wd: u64| {
        let ow = wd.min(sw64);
        (ow, round(ow * sh64, sw64).max(1))
    };
    let by_height = |hd: u64| {
        let oh = hd.min(sh64);
        (round(oh * sw64, sh64).max(1), oh)
    };
    let mut sizes: Vec<(u32, u32)> = Vec::new();
    for density in &transform.densities {
        let d = u64::from(*density);
        let wd = transform.width.map(|w| u64::from(w) * d);
        let hd = transform.height.map(|h| u64::from(h) * d);
        let (ow, oh) = match (wd, hd, fit) {
            (Some(wd), None, _) => by_width(wd),
            (None, Some(hd), _) => by_height(hd),
            (Some(wd), Some(hd), Some(Fit::Contain)) => {
                if wd * sh64 <= hd * sw64 {
                    by_width(wd)
                } else {
                    by_height(hd)
                }
            }
            (Some(wd), Some(hd), _) => {
                let (cw, ch) = (u64::from(crop.width), u64::from(crop.height));
                if wd <= cw && hd <= ch {
                    (wd, hd)
                } else {
                    (cw, ch)
                }
            }
            (None, None, _) => continue,
        };
        let size = (narrow(ow), narrow(oh));
        if !sizes.contains(&size) {
            sizes.push(size);
        }
    }
    sizes.sort_by_key(|&(width, height)| (width, height));
    Geometry { crop, sizes }
}

/// One planned derivative of an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    /// The transform's handle (`oxleaf-thumb` for the thumbnail, `x` for an ad-hoc size).
    pub(crate) transform: String,
    /// An ad-hoc size: its row has no transform and its key starts with `x/`.
    pub(crate) adhoc: bool,
    pub(crate) crop: Crop,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) encoding: Encoding,
    /// The quality of a lossy encoding; `None` for a lossless one.
    pub(crate) quality: Option<u8>,
    /// The first 16 hex characters of the SHA-256 of its spec.
    pub(crate) spec_hash: String,
    /// The key after `assets/{asset id}/`.
    pub(crate) storage_key: String,
}

impl Planned {
    fn new(
        transform: &str,
        crop: Crop,
        size: (u32, u32),
        encoding: Encoding,
        quality: Option<u8>,
    ) -> Planned {
        Planned::build(transform, false, crop, size, encoding, quality)
    }

    fn build(
        transform: &str,
        adhoc: bool,
        crop: Crop,
        (width, height): (u32, u32),
        encoding: Encoding,
        quality: Option<u8>,
    ) -> Planned {
        let quality = if encoding.lossless() {
            None
        } else {
            quality.or(encoding.default_quality())
        };
        let compression = quality.map_or_else(|| "ll".to_owned(), |q| format!("q{q}"));
        let spec = format!(
            "{PIPELINE}|{transform}|{},{},{},{}|{width}x{height}|{}|{compression}|{}",
            crop.x,
            crop.y,
            crop.width,
            crop.height,
            encoding.format(),
            encoding.encoder(),
        );
        let spec_hash = super::hex(&Sha256::digest(spec.as_bytes()))[..16].to_owned();
        let storage_key = if adhoc {
            format!("x/{width}x{height}-{spec_hash}.{}", encoding.extension())
        } else {
            format!(
                "t/{transform}/{width}x{height}-{spec_hash}.{}",
                encoding.extension()
            )
        };
        Planned {
            transform: transform.to_owned(),
            adhoc,
            crop,
            width,
            height,
            encoding,
            quality,
            spec_hash,
            storage_key,
        }
    }
}

/// The derivatives of one transform on an image: each size, ascending, in each format of its list.
/// The thumbnail keeps only the last format of the list.
pub(crate) fn plan_transform(
    transform: &Transform,
    facts: &ImageFacts,
) -> (Geometry, Vec<Planned>) {
    let geometry = geometry(transform, facts.width, facts.height, facts.focal_point);
    let mut formats = format_list(transform.format, facts);
    if transform.handle == THUMBNAIL {
        formats = formats.split_off(formats.len().saturating_sub(1));
    }
    let planned = geometry
        .sizes
        .iter()
        .flat_map(|&size| {
            formats.iter().map(move |&encoding| {
                Planned::new(
                    transform.handle,
                    geometry.crop,
                    size,
                    encoding,
                    transform.quality,
                )
            })
        })
        .collect();
    (geometry, planned)
}

/// The plan of an image: the built-in thumbnail, then every registered transform in registration
/// order.
pub(crate) fn plan(transforms: &[Transform], facts: &ImageFacts) -> Vec<Planned> {
    std::iter::once(Transform::thumbnail())
        .chain(transforms.iter().cloned())
        .flat_map(|transform| plan_transform(&transform, facts).1)
        .collect()
}

/// The derivative of an ad-hoc size on an image: the geometry of a transform with the single
/// density 1, in the last format of the format list.
pub(crate) fn plan_adhoc(
    width: Option<u32>,
    height: Option<u32>,
    fit: Option<Fit>,
    format: OutputFormat,
    quality: Option<u8>,
    facts: &ImageFacts,
) -> Option<Planned> {
    let mut transform = Transform::new(ADHOC);
    transform.width = width;
    transform.height = height;
    transform.fit = fit;
    transform.densities = vec![1];
    transform.format = format;
    let geometry = geometry(&transform, facts.width, facts.height, facts.focal_point);
    let size = *geometry.sizes.first()?;
    let encoding = *format_list(format, facts).last()?;
    Some(Planned::build(
        ADHOC,
        true,
        geometry.crop,
        size,
        encoding,
        quality,
    ))
}

/// The planned thumbnail of an image.
pub(crate) fn thumbnail(facts: &ImageFacts) -> Option<Planned> {
    plan_transform(&Transform::thumbnail(), facts).1.pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(width: u32, height: u32, x: u8, y: u8) -> ImageFacts {
        ImageFacts {
            width,
            height,
            focal_point: FocalPoint { x, y },
            lossless: false,
            has_alpha: false,
        }
    }

    fn crop(x: u32, y: u32, width: u32, height: u32) -> Crop {
        Crop {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn the_worked_example_of_the_hero_image() {
        let hero = facts(2400, 1600, 50, 40);
        let cases = [
            (
                Transform::new("card").width(600).height(400),
                crop(0, 0, 2400, 1600),
                vec![(600, 400), (1200, 800)],
            ),
            (
                Transform::new("square").width(400).height(400),
                crop(400, 0, 1600, 1600),
                vec![(400, 400), (800, 800)],
            ),
            (
                Transform::new("wide").width(1200).height(500),
                crop(0, 240, 2400, 1000),
                vec![(1200, 500), (2400, 1000)],
            ),
            (
                Transform::thumbnail(),
                crop(0, 0, 2400, 1600),
                vec![(480, 320)],
            ),
        ];
        for (transform, expected_crop, expected_sizes) in cases {
            let geometry = geometry(&transform, hero.width, hero.height, hero.focal_point);
            assert_eq!(geometry.crop, expected_crop, "{}", transform.handle);
            assert_eq!(geometry.sizes, expected_sizes, "{}", transform.handle);
        }
    }

    #[test]
    fn sizes_are_never_upscaled_and_rounded_half_up() {
        let quad = facts(800, 600, 50, 50);
        let h200 = geometry(
            &Transform::new("h200").height(200),
            800,
            600,
            quad.focal_point,
        );
        assert_eq!(h200.sizes, [(267, 200), (533, 400)]);
        let big = geometry(
            &Transform::new("big").width(2000),
            800,
            600,
            quad.focal_point,
        );
        assert_eq!(big.sizes, [(800, 600)]);
        let banner = geometry(
            &Transform::new("banner").width(1200).height(600),
            800,
            600,
            quad.focal_point,
        );
        assert_eq!(banner.crop, crop(0, 100, 800, 400));
        assert_eq!(banner.sizes, [(800, 400)]);
        let team = geometry(
            &Transform::new("card").width(600).height(400),
            800,
            800,
            FocalPoint { x: 50, y: 30 },
        );
        assert_eq!(team.crop, crop(0, 80, 800, 533));
        assert_eq!(team.sizes, [(600, 400), (800, 533)]);
    }

    #[test]
    fn the_format_lists_follow_the_source() {
        let mut image = facts(800, 600, 50, 50);
        assert_eq!(format_list(OutputFormat::Auto, &image), [Encoding::Jpeg]);
        image.has_alpha = true;
        assert_eq!(format_list(OutputFormat::Auto, &image), [Encoding::Png]);
        image.lossless = true;
        assert_eq!(
            format_list(OutputFormat::Auto, &image),
            [Encoding::WebpLossless, Encoding::Png]
        );
        assert_eq!(
            format_list(OutputFormat::Webp, &facts(1, 1, 50, 50)),
            [Encoding::WebpLossless]
        );
    }

    #[test]
    fn an_adhoc_size_has_one_density_the_last_format_and_an_x_key() {
        let mut quad = facts(800, 600, 50, 50);
        let planned =
            plan_adhoc(Some(500), None, None, OutputFormat::Auto, None, &quad).expect("planned");
        assert!(planned.adhoc);
        assert_eq!((planned.width, planned.height), (500, 375));
        assert_eq!(planned.encoding, Encoding::Jpeg);
        assert_eq!(
            planned.storage_key,
            format!("x/500x375-{}.jpg", planned.spec_hash)
        );
        let expected = crate::asset::hex(&Sha256::digest(
            b"v1|x|0,0,800,600|500x375|jpeg|q80|image-jpeg",
        ));
        assert_eq!(planned.spec_hash, expected[..16]);
        quad.lossless = true;
        let contain = plan_adhoc(
            Some(200),
            Some(200),
            Some(Fit::Contain),
            OutputFormat::Auto,
            None,
            &quad,
        )
        .expect("planned");
        assert_eq!(
            (contain.width, contain.height, contain.encoding),
            (200, 150, Encoding::Png)
        );
        let big =
            plan_adhoc(Some(2000), None, None, OutputFormat::Auto, None, &quad).expect("planned");
        assert_eq!((big.width, big.height), (800, 600));
    }

    #[test]
    fn the_key_carries_the_spec_hash() {
        let planned = Planned::new(
            "cover",
            crop(0, 0, 800, 600),
            (300, 200),
            Encoding::Jpeg,
            None,
        );
        assert_eq!(planned.quality, Some(80));
        assert_eq!(planned.spec_hash.len(), 16);
        assert_eq!(
            planned.storage_key,
            format!("t/cover/300x200-{}.jpg", planned.spec_hash)
        );
        let expected = crate::asset::hex(&Sha256::digest(
            b"v1|cover|0,0,800,600|300x200|jpeg|q80|image-jpeg",
        ));
        assert_eq!(planned.spec_hash, expected[..16]);
    }
}

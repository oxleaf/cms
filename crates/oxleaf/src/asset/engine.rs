//! `TransformEngine`: how an image's derivatives are made, in pure Rust.
//!
//! All derivatives that are generated together come from one decode: the original is decoded with
//! `image` (the pixel limit checked from the header and from the decoder before pixel data is
//! allocated), the EXIF orientation is applied, the pixels become 8-bit RGB or RGBA, and each
//! derivative is cropped and resized with `fast_image_resize` (Lanczos3, on premultiplied alpha)
//! and encoded. A derivative carries no EXIF and no XMP; it embeds the source's ICC profile. A JPEG
//! of a source with alpha is flattened onto white. The work is synchronous: callers run it on the
//! framework's blocking pool.

use std::io::Cursor;

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{self, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader, Limits};
use laravel::storage::Bytes;

use super::plan::{Encoding, Planned};
use crate::action::{Error, ErrorData, ErrorKind};

/// Why an original does not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecodeFailure {
    /// Width × height is above the pixel limit.
    TooManyPixels,
    /// The header or the pixel data cannot be read.
    Unreadable,
}

/// A decoded original, as stored: its pixels before the EXIF orientation, the orientation and its
/// ICC profile.
pub(crate) struct Decoded {
    image: DynamicImage,
    orientation: Orientation,
    icc: Option<Vec<u8>>,
}

impl Decoded {
    /// The display size: the stored size with width and height swapped for a rotation by 90 or
    /// 270 degrees.
    pub(crate) fn display_size(&self) -> (u32, u32) {
        let swapped = matches!(
            self.orientation,
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        );
        if swapped {
            (self.image.height(), self.image.width())
        } else {
            (self.image.width(), self.image.height())
        }
    }

    pub(crate) fn has_alpha(&self) -> bool {
        self.image.color().has_alpha()
    }
}

/// The source of the derivatives: the oriented image as 8-bit RGB or RGBA.
struct Source {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    alpha: bool,
    icc: Option<Vec<u8>>,
}

/// A planned derivative and its encoded bytes, or the encoder's error.
pub(crate) type Rendered = (Planned, Result<Bytes, String>);

/// Produces image derivatives.
pub(crate) struct TransformEngine;

impl TransformEngine {
    /// Decodes an original of the file type `handle` (`jpeg`, `png` or `webp`). Width × height is
    /// checked against `max_pixels` from the header and again from the decoder, both before any
    /// pixel data is allocated.
    pub(crate) fn decode(
        bytes: &[u8],
        handle: &str,
        max_pixels: u64,
    ) -> Result<Decoded, DecodeFailure> {
        let too_many =
            |(width, height): (u32, u32)| u64::from(width) * u64::from(height) > max_pixels;
        let (format, header) = super::validate::header(handle, bytes);
        let header = header.ok_or(DecodeFailure::Unreadable)?;
        if too_many(header) {
            return Err(DecodeFailure::TooManyPixels);
        }
        let unreadable = |_| DecodeFailure::Unreadable;
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_alloc = Some(max_pixels.saturating_mul(8).max(64 * 1024 * 1024));
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(unreadable)?;
        // The reader's allocation limit does not bound the pixel buffer of `from_decoder`, so the
        // decoder's own dimensions are checked before it allocates.
        if too_many(decoder.dimensions()) {
            return Err(DecodeFailure::TooManyPixels);
        }
        let orientation = decoder.orientation().map_err(unreadable)?;
        let icc = decoder.icc_profile().ok().flatten();
        let image = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
        Ok(Decoded {
            image,
            orientation,
            icc,
        })
    }

    /// Every planned derivative of a decoded original, in the given order.
    pub(crate) fn render(decoded: Decoded, planned: Vec<Planned>) -> Vec<Rendered> {
        if planned.is_empty() {
            return Vec::new();
        }
        let source = source(decoded);
        let mut resizer = Resizer::new();
        planned
            .into_iter()
            .map(|planned| {
                let bytes = derivative(&mut resizer, &source, &planned).map(Bytes::from);
                (planned, bytes)
            })
            .collect()
    }

    /// Decodes an original and renders the planned derivatives on the framework's blocking pool.
    ///
    /// # Errors
    ///
    /// `Internal` when the original no longer decodes or the blocking pool fails.
    ///
    /// # Panics
    ///
    /// Panics outside an app context.
    pub(crate) async fn generate(
        original: Bytes,
        handle: String,
        max_pixels: u64,
        planned: Vec<Planned>,
    ) -> Result<Vec<Rendered>, Error> {
        laravel::task::spawn_blocking(move || {
            TransformEngine::decode(&original, &handle, max_pixels)
                .map(|decoded| TransformEngine::render(decoded, planned))
        })
        .await
        .map_err(|error| internal(format!("the transforms did not finish: {error}")))?
        .map_err(|failure| internal(format!("the original does not decode: {failure:?}")))
    }
}

fn internal(message: String) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

/// The oriented image as 8-bit RGB, or RGBA when it has an alpha channel.
fn source(decoded: Decoded) -> Source {
    let Decoded {
        mut image,
        orientation,
        icc,
    } = decoded;
    image.apply_orientation(orientation);
    let alpha = image.color().has_alpha();
    let (width, height) = (image.width(), image.height());
    let pixels = if alpha {
        image.into_rgba8().into_raw()
    } else {
        image.into_rgb8().into_raw()
    };
    Source {
        pixels,
        width,
        height,
        alpha,
        icc,
    }
}

/// One derivative: the crop rectangle resized to the output size, then encoded.
fn derivative(
    resizer: &mut Resizer,
    source: &Source,
    planned: &Planned,
) -> Result<Vec<u8>, String> {
    let pixel_type = if source.alpha {
        PixelType::U8x4
    } else {
        PixelType::U8x3
    };
    let from = ImageRef::new(source.width, source.height, &source.pixels, pixel_type)
        .map_err(|error| error.to_string())?;
    let mut to = Image::new(planned.width, planned.height, pixel_type);
    let crop = planned.crop;
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
        .crop(
            f64::from(crop.x),
            f64::from(crop.y),
            f64::from(crop.width),
            f64::from(crop.height),
        )
        .use_alpha(true);
    resizer
        .resize(&from, &mut to, &options)
        .map_err(|error| error.to_string())?;
    encode(planned, to.into_vec(), source.alpha, source.icc.as_deref())
        .map_err(|error| error.to_string())
}

/// Encodes 8-bit pixels in the planned encoding, with the source's ICC profile.
fn encode(
    planned: &Planned,
    pixels: Vec<u8>,
    alpha: bool,
    icc: Option<&[u8]>,
) -> image::ImageResult<Vec<u8>> {
    let (width, height) = (planned.width, planned.height);
    let mut out = Vec::new();
    let color = if alpha {
        ExtendedColorType::Rgba8
    } else {
        ExtendedColorType::Rgb8
    };
    let with_icc = |encoder: &mut dyn ImageEncoderIcc| {
        if let Some(icc) = icc {
            encoder.icc(icc.to_vec());
        }
    };
    match planned.encoding {
        Encoding::Jpeg => {
            let rgb = if alpha { flatten(&pixels) } else { pixels };
            let mut encoder =
                JpegEncoder::new_with_quality(&mut out, planned.quality.unwrap_or(80));
            with_icc(&mut encoder);
            encoder.write_image(&rgb, width, height, ExtendedColorType::Rgb8)?;
        }
        Encoding::Png => {
            let mut encoder = PngEncoder::new_with_quality(
                &mut out,
                png::CompressionType::Default,
                png::FilterType::Adaptive,
            );
            with_icc(&mut encoder);
            encoder.write_image(&pixels, width, height, color)?;
        }
        Encoding::WebpLossless => {
            let mut encoder = WebPEncoder::new_lossless(&mut out);
            with_icc(&mut encoder);
            encoder.write_image(&pixels, width, height, color)?;
        }
    }
    Ok(out)
}

/// The ICC profile of an encoder, through `ImageEncoder::set_icc_profile`. An encoder that cannot
/// embed one writes the derivative without it.
trait ImageEncoderIcc {
    fn icc(&mut self, profile: Vec<u8>);
}

impl<E: ImageEncoder> ImageEncoderIcc for E {
    fn icc(&mut self, profile: Vec<u8>) {
        let _ = self.set_icc_profile(profile);
    }
}

/// RGBA pixels composited onto white, as RGB: `c × a + 255 × (255 − a)`, divided by 255 and
/// rounded.
fn flatten(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| {
            let alpha = u32::from(pixel[3]);
            let over_white = move |channel: u8| {
                let mixed = u32::from(channel) * alpha + 255 * (255 - alpha);
                u8::try_from((mixed + 127) / 255).unwrap_or(u8::MAX)
            };
            [
                over_white(pixel[0]),
                over_white(pixel[1]),
                over_white(pixel[2]),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_pixels_become_white_and_opaque_ones_stay() {
        assert_eq!(
            flatten(&[255, 0, 0, 0, 255, 0, 0, 255, 0, 0, 0, 128]),
            [255, 255, 255, 255, 0, 0, 127, 127, 127]
        );
    }
}

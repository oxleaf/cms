//! The SVG check: an SVG is parsed with an XML parser, never matched with patterns over its text,
//! and refused when it has active content.

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;

/// The namespace of an SVG root.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Elements an SVG may not contain, compared without regard to case.
const ACTIVE_ELEMENTS: [&str; 7] = [
    "script",
    "foreignobject",
    "iframe",
    "embed",
    "object",
    "audio",
    "video",
];

/// The only `data:` URLs an `href` may hold.
const IMAGE_DATA: [&str; 4] = [
    "data:image/png",
    "data:image/jpeg",
    "data:image/gif",
    "data:image/webp",
];

/// Why an SVG is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SvgFailure {
    /// Not well-formed XML, or the root is not `svg` in the SVG namespace.
    NotSvg,
    /// It has active content.
    Unsafe,
}

/// Checks an SVG and returns its dimensions: the root's `width` and `height` when both are plain
/// numbers (an optional `px` unit), else the third and fourth number of `viewBox`, rounded to whole
/// pixels; `None` when neither gives them.
///
/// It is refused as unsafe when it has a document type declaration with an internal subset or an
/// entity declaration; an element `script`, `foreignObject`, `iframe`, `embed`, `object`, `audio`
/// or `video`; an attribute whose local name starts with `on`; an `href` that starts with neither
/// `#` nor an image `data:` URL; or an attribute value or `style` text that, without white space
/// and control characters, holds `javascript:`, `@import` or a `url(` that does not point into the
/// document.
pub(crate) fn check(bytes: &[u8]) -> Result<Option<(u32, u32)>, SvgFailure> {
    let text = std::str::from_utf8(bytes).map_err(|_| SvgFailure::NotSvg)?;
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut reader = NsReader::from_str(text);
    let mut depth = 0usize;
    let mut roots = 0usize;
    let mut dimensions = None;
    let mut unsafe_content = false;
    let mut in_style = 0usize;
    let mut style_text = String::new();
    loop {
        let (namespace, event) = reader
            .read_resolved_event()
            .map_err(|_| SvgFailure::NotSvg)?;
        let namespace = match namespace {
            ResolveResult::Bound(namespace) => Some(namespace.into_inner().to_owned()),
            _ => None,
        };
        match event {
            Event::DocType(doctype) => {
                let declaration: &str = &doctype;
                if declaration.contains('[') || declaration.contains("<!ENTITY") {
                    unsafe_content = true;
                }
            }
            Event::Start(element) | Event::Empty(element) if depth == 0 && roots > 0 => {
                let _ = element;
                return Err(SvgFailure::NotSvg);
            }
            Event::Start(element) => {
                if depth == 0 {
                    roots += 1;
                    dimensions = root(&element, namespace.as_deref())?;
                }
                unsafe_content |= is_unsafe(&element)?;
                if local(&element).eq_ignore_ascii_case("style") {
                    in_style += 1;
                }
                depth += 1;
            }
            Event::Empty(element) => {
                if depth == 0 {
                    roots += 1;
                    dimensions = root(&element, namespace.as_deref())?;
                }
                unsafe_content |= is_unsafe(&element)?;
            }
            Event::End(element) => {
                depth = depth.checked_sub(1).ok_or(SvgFailure::NotSvg)?;
                if in_style > 0
                    && element
                        .local_name()
                        .into_inner()
                        .eq_ignore_ascii_case("style")
                {
                    in_style -= 1;
                }
            }
            Event::Text(text) if in_style > 0 => style_text.push_str(&text),
            Event::CData(data) if in_style > 0 => style_text.push_str(&data),
            Event::GeneralRef(reference) if in_style > 0 => {
                if let Ok(Some(character)) = reference.resolve_char_ref() {
                    style_text.push(character);
                }
            }
            Event::Text(text) if depth == 0 && !text.trim().is_empty() => {
                return Err(SvgFailure::NotSvg);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if roots != 1 || depth != 0 {
        return Err(SvgFailure::NotSvg);
    }
    if unsafe_content || is_active_text(&style_text) {
        return Err(SvgFailure::Unsafe);
    }
    Ok(dimensions)
}

/// The local name of an element.
fn local<'a>(element: &'a BytesStart<'_>) -> &'a str {
    element.local_name().into_inner()
}

/// Checks the root element and reads its dimensions.
fn root(
    element: &BytesStart<'_>,
    namespace: Option<&str>,
) -> Result<Option<(u32, u32)>, SvgFailure> {
    if local(element) != "svg" || namespace != Some(SVG_NAMESPACE) {
        return Err(SvgFailure::NotSvg);
    }
    let mut width = None;
    let mut height = None;
    let mut view_box = None;
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|_| SvgFailure::NotSvg)?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| SvgFailure::NotSvg)?
            .into_owned();
        match attribute.key.into_inner() {
            "width" => width = pixels(&value),
            "height" => height = pixels(&value),
            "viewBox" => view_box = Some(value),
            _ => {}
        }
    }
    if let (Some(width), Some(height)) = (width, height) {
        return Ok(Some((width, height)));
    }
    let numbers: Vec<f64> = view_box
        .as_deref()
        .unwrap_or_default()
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .unwrap_or_default();
    Ok(match numbers.as_slice() {
        [_, _, width, height] => whole(*width).zip(whole(*height)),
        _ => None,
    })
}

/// A plain number with an optional `px` unit, rounded to whole pixels.
fn pixels(value: &str) -> Option<u32> {
    let value = value.trim();
    let number = value.strip_suffix("px").unwrap_or(value);
    whole(number.parse().ok()?)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is checked to be a positive finite number below u32::MAX first"
)]
fn whole(number: f64) -> Option<u32> {
    let rounded = number.round();
    (rounded.is_finite() && rounded >= 1.0 && rounded < f64::from(u32::MAX))
        .then_some(rounded as u32)
}

/// Whether an element or one of its attributes is active content.
fn is_unsafe(element: &BytesStart<'_>) -> Result<bool, SvgFailure> {
    let name = local(element).to_ascii_lowercase();
    if ACTIVE_ELEMENTS.contains(&name.as_str()) {
        return Ok(true);
    }
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|_| SvgFailure::NotSvg)?;
        let key = attribute.key.local_name().into_inner().to_ascii_lowercase();
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| SvgFailure::NotSvg)?;
        if key.starts_with("on") {
            return Ok(true);
        }
        if key == "href" {
            let target = value.trim().to_ascii_lowercase();
            if !target.starts_with('#') && !IMAGE_DATA.iter().any(|data| target.starts_with(data)) {
                return Ok(true);
            }
        }
        if is_active_text(&value) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a text, without ASCII white space and control characters and in lowercase, holds
/// `javascript:`, `@import`, or `url(` followed by anything other than `#` (optionally quoted).
fn is_active_text(text: &str) -> bool {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_ascii_control())
        .flat_map(char::to_lowercase)
        .collect();
    if compact.contains("javascript:") || compact.contains("@import") {
        return true;
    }
    compact.match_indices("url(").any(|(at, _)| {
        let rest = compact[at + 4..].trim_start_matches(['"', '\'']);
        !rest.starts_with('#')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80" viewBox="0 0 120 80"><rect width="120" height="80" fill="#0a0"/></svg>"##;

    #[test]
    fn a_plain_svg_passes_with_its_dimensions() {
        assert_eq!(check(PLAIN.as_bytes()), Ok(Some((120, 80))));
        let view_box =
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100%" viewBox="0 0 10.4 20.6"/>"#;
        assert_eq!(check(view_box.as_bytes()), Ok(Some((10, 21))));
    }

    #[test]
    fn active_content_is_refused() {
        let cases = [
            PLAIN.replace("</svg>", "<script>alert(1)</script></svg>"),
            PLAIN.replace("<svg ", "<svg onload=\"alert(1)\" "),
            PLAIN.replace("</svg>", "<image href=\"https://example.test/x.png\"/></svg>"),
            format!("<?xml version=\"1.0\"?><!DOCTYPE svg [<!ENTITY x \"y\">]>{PLAIN}"),
            PLAIN.replace("</svg>", "<foreignObject/></svg>"),
            PLAIN.replace("</svg>", "<style>@im port url(x.css)</style></svg>"),
            PLAIN.replace("fill=\"#0a0\"", "fill=\"url( 'http://x' )\""),
            PLAIN.replace("</svg>", "<a xlink:href=\"java&#115;cript:x\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"/></svg>"),
        ];
        for case in cases {
            assert_eq!(check(case.as_bytes()), Err(SvgFailure::Unsafe), "{case}");
        }
        let safe = PLAIN.replace("fill=\"#0a0\"", "fill=\"url(#grad)\"");
        assert!(check(safe.as_bytes()).is_ok());
    }

    #[test]
    fn a_document_that_is_no_svg_is_a_content_mismatch() {
        for case in [
            "<svg width=\"1\" height=\"1\"/>",
            "<html xmlns=\"http://www.w3.org/2000/svg\"/>",
            "<svg xmlns=\"http://www.w3.org/2000/svg\">",
            "not xml",
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/><svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        ] {
            assert_eq!(check(case.as_bytes()), Err(SvgFailure::NotSvg), "{case}");
        }
    }
}

//! The shell document: the HTML that loads the bundle, with the boot payload as JSON.

use laravel::http::{Response, header};
use serde_json::Value;

use super::bundle::{BundleFacts, STATIC_BASE};

/// The policy of every document answer: no framing by another origin, scripts from the admin's
/// own origin only (the shell has no inline script; the boot payload is a JSON element, which
/// does not run), no plugins and no `<base>`. The admin sets it itself, so it holds also in an
/// app that removes the framework's global `SecurityHeaders` middleware.
pub(crate) const CONTENT_SECURITY_POLICY: &str =
    "frame-ancestors 'self'; script-src 'self'; object-src 'none'; base-uri 'none'";

/// The text of a request for a document while the bundle is missing.
pub(crate) const NOT_BUILT: &str =
    "The Oxleaf admin bundle is not built. Run: pnpm --filter @oxleaf/admin build";

/// The 503 of a document request without a built bundle.
pub(crate) fn not_built() -> Response {
    with_document_headers(
        Response::new(NOT_BUILT)
            .with_status(503)
            .with_header(header::CONTENT_TYPE, "text/plain; charset=utf-8"),
    )
}

/// The headers of every document answer: no caching, and the framing and script policy.
fn with_document_headers(response: Response) -> Response {
    response
        .with_header(header::CACHE_CONTROL, "no-store")
        .with_header(header::X_FRAME_OPTIONS, "SAMEORIGIN")
        .with_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .with_header(header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY)
}

/// The shell with this status, admin language, theme and boot payload.
pub(crate) fn document(
    facts: &BundleFacts,
    status: u16,
    language: &str,
    theme: &str,
    boot: &Value,
) -> Response {
    let mut html = String::with_capacity(2048);
    html.push_str("<!doctype html>\n");
    html.push_str(&format!(
        "<html lang=\"{}\" data-theme=\"{}\">\n<head>\n",
        attribute(language),
        attribute(theme)
    ));
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str("<meta name=\"robots\" content=\"noindex, nofollow\">\n");
    html.push_str("<title>Oxleaf</title>\n");
    if let Some([svg, png32, png16]) = &facts.icons {
        html.push_str(&format!(
            "<link rel=\"icon\" type=\"image/svg+xml\" href=\"{}\">\n",
            href(svg)
        ));
        html.push_str(&format!(
            "<link rel=\"icon\" type=\"image/png\" sizes=\"32x32\" href=\"{}\">\n",
            href(png32)
        ));
        html.push_str(&format!(
            "<link rel=\"icon\" type=\"image/png\" sizes=\"16x16\" href=\"{}\">\n",
            href(png16)
        ));
    }
    for style in &facts.styles {
        html.push_str(&format!(
            "<link rel=\"stylesheet\" href=\"{}\">\n",
            href(style)
        ));
    }
    for preload in &facts.preloads {
        html.push_str(&format!(
            "<link rel=\"modulepreload\" href=\"{}\">\n",
            href(preload)
        ));
    }
    if let Some(script) = &facts.script {
        html.push_str(&format!(
            "<script type=\"module\" src=\"{}\"></script>\n",
            href(script)
        ));
    }
    html.push_str("</head>\n<body>\n<div id=\"oxleaf-admin\"></div>\n");
    html.push_str("<script type=\"application/json\" id=\"oxleaf-boot\">");
    html.push_str(&boot_json(boot));
    html.push_str("</script>\n</body>\n</html>\n");
    with_document_headers(
        Response::new(html)
            .with_status(status)
            .with_header(header::CONTENT_TYPE, "text/html; charset=utf-8"),
    )
}

/// The URL of a bundle file.
fn href(path: &str) -> String {
    attribute(&format!("{STATIC_BASE}{path}"))
}

/// Text for a double-quoted attribute value.
fn attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The boot payload as JSON that no content can end the script element with: `<`, `>`, `&`, U+2028
/// and U+2029 are written as JSON escapes.
pub(crate) fn boot_json(boot: &Value) -> String {
    let json = boot.to_string();
    let mut out = String::with_capacity(json.len());
    for character in json.chars() {
        match character {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boot_payload_cannot_end_its_element() {
        let json = boot_json(&serde_json::json!({ "t": "</script><b>&\u{2028}\u{2029}" }));

        assert_eq!(
            json,
            concat!(
                r#"{"t":""#,
                r"\u003c/script\u003e\u003cb\u003e\u0026\u2028\u2029",
                r#""}"#
            )
        );
        assert_eq!(
            serde_json::from_str::<Value>(&json).expect("still JSON")["t"],
            "</script><b>&\u{2028}\u{2029}"
        );
    }
}

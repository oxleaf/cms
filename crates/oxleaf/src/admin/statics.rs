//! R1: the files of the bundle under `/admin/_static/`, with their precompressed siblings.

use laravel::http::{Request, Response, header};

use super::bundle::AdminBundle;

/// The answer to `GET /admin/_static/{*path}`: a file under `assets/` of the bundle, Brotli or gzip
/// when the client accepts it and the sibling exists, cached for a year. No session, cookie or
/// database is touched.
pub(crate) fn serve(bundle: &AdminBundle, request: &Request) -> Response {
    let raw = request
        .path()
        .strip_prefix(super::bundle::STATIC_BASE)
        .unwrap_or_default();
    let Some(path) = plain(raw) else {
        return not_found();
    };
    if path.ends_with(".gz") || path.ends_with(".br") || !path.starts_with("assets/") {
        return not_found();
    }
    let Some(plain_bytes) = bundle.file(path) else {
        return not_found();
    };
    let accepted = accepted_encodings(request.header(header::ACCEPT_ENCODING));
    let (bytes, encoding) = if accepted.0
        && let Some(bytes) = bundle.file(&format!("{path}.br"))
    {
        (bytes, Some("br"))
    } else if accepted.1
        && let Some(bytes) = bundle.file(&format!("{path}.gz"))
    {
        (bytes, Some("gzip"))
    } else {
        (plain_bytes, None)
    };
    let mut response = Response::new(bytes.into_owned())
        .with_status(200)
        .with_header(header::CONTENT_TYPE, content_type(path))
        .with_header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .with_header(header::VARY, "Accept-Encoding")
        .with_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(encoding) = encoding {
        response = response.with_header(header::CONTENT_ENCODING, encoding);
    }
    response
}

/// The path when it is plain: no `..` or `.`-led segment, no encoded separator, no NUL.
fn plain(raw: &str) -> Option<&str> {
    if raw.contains('%') || raw.contains('\0') || raw.contains('\\') {
        return None;
    }
    raw.split('/')
        .all(|segment| !segment.is_empty() && !segment.starts_with('.'))
        .then_some(raw)
}

/// Whether the client accepts Brotli and gzip.
fn accepted_encodings(header: Option<&str>) -> (bool, bool) {
    let mut brotli = false;
    let mut gzip = false;
    for part in header.unwrap_or_default().split(',') {
        let mut pieces = part.split(';');
        let name = pieces
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let refused = pieces.any(|piece| {
            piece
                .trim()
                .strip_prefix("q=")
                .is_some_and(|q| q.trim().parse::<f32>().is_ok_and(|q| q <= 0.0))
        });
        if refused {
            continue;
        }
        match name.as_str() {
            "br" => brotli = true,
            "gzip" => gzip = true,
            _ => {}
        }
    }
    (brotli, gzip)
}

/// The `Content-Type` of a file by its extension.
fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn not_found() -> Response {
    Response::new("Not Found")
        .with_status(404)
        .with_header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_encodings_follow_the_accept_encoding_header() {
        assert_eq!(accepted_encodings(None), (false, false));
        assert_eq!(accepted_encodings(Some("gzip")), (false, true));
        assert_eq!(accepted_encodings(Some("br, gzip")), (true, true));
        assert_eq!(accepted_encodings(Some("br;q=0, gzip")), (false, true));
    }

    #[test]
    fn only_plain_paths_are_served() {
        assert_eq!(plain("assets/a.js"), Some("assets/a.js"));
        assert_eq!(plain("assets/%2e%2e/manifest.json"), None);
        assert_eq!(plain("assets/../manifest.json"), None);
        assert_eq!(plain("assets/"), None);
    }
}

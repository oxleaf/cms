//! The one URL check of every link that reaches a page: [`sanitize_url`].

/// Which URLs [`sanitize_url`] lets through.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UrlPolicy {
    /// A link: a fragment, a path on the same origin, or an `http`, `https`, `mailto` or `tel`
    /// URL.
    Link,
    /// A web address: an `http` or `https` URL only.
    Web,
}

impl UrlPolicy {
    fn allows(self, scheme: &str) -> bool {
        match self {
            UrlPolicy::Link => matches!(scheme, "http" | "https" | "mailto" | "tel"),
            UrlPolicy::Web => matches!(scheme, "http" | "https"),
        }
    }
}

/// The cleaned URL when the policy allows it, else `None`.
///
/// Tabs, line feeds and carriage returns are removed anywhere, and characters at or below U+0020
/// at either end. What is left must hold no control character, and is then a fragment or a
/// same-origin path (policy `Link` only), or starts with an allowed scheme, compared without
/// regard to case. The result is the cleaned input, not re-encoded.
#[must_use]
pub fn sanitize_url(url: &str, policy: UrlPolicy) -> Option<String> {
    let removed: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let cleaned = removed.trim_matches(|c: char| c <= '\u{20}');
    if cleaned.is_empty() || cleaned.chars().any(|c| c < '\u{20}' || c == '\u{7f}') {
        return None;
    }
    if policy == UrlPolicy::Link {
        if cleaned.starts_with('#') {
            return Some(cleaned.to_owned());
        }
        let mut chars = cleaned.chars();
        if chars.next() == Some('/') && !matches!(chars.next(), Some('/' | '\\')) {
            return Some(cleaned.to_owned());
        }
    }
    let scheme = scheme_of(cleaned)?;
    policy
        .allows(&scheme.to_ascii_lowercase())
        .then(|| cleaned.to_owned())
}

/// The scheme of `^[A-Za-z][A-Za-z0-9+.-]*:`, without the colon.
fn scheme_of(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')))
    .then_some(scheme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_fragments_are_links_but_not_web_addresses() {
        assert_eq!(
            sanitize_url("/about", UrlPolicy::Link).as_deref(),
            Some("/about")
        );
        assert_eq!(sanitize_url("/", UrlPolicy::Link).as_deref(), Some("/"));
        assert_eq!(
            sanitize_url("#top", UrlPolicy::Link).as_deref(),
            Some("#top")
        );
        assert_eq!(sanitize_url("/about", UrlPolicy::Web), None);
        assert_eq!(sanitize_url("//evil.example", UrlPolicy::Link), None);
        assert_eq!(sanitize_url("/\\evil.example", UrlPolicy::Link), None);
    }

    #[test]
    fn a_scheme_is_compared_in_lower_case_after_cleaning() {
        assert_eq!(
            sanitize_url(" HTTPS://example.com\n", UrlPolicy::Web).as_deref(),
            Some("HTTPS://example.com")
        );
        assert_eq!(sanitize_url("java\tscript:alert(1)", UrlPolicy::Link), None);
        assert_eq!(sanitize_url("a\u{7f}b:", UrlPolicy::Link), None);
        assert_eq!(sanitize_url("1http://x", UrlPolicy::Link), None);
    }
}

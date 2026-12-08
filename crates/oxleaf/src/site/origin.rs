//! Origins from the environment.
//!
//! The parser is Oxleaf's own, not a general URL parser: it accepts exactly the absolute `http` and
//! `https` URLs that name an origin, and it never converts an internationalized host name to
//! punycode: such a host must be given in its `xn--` form.

use std::fmt;
use std::net::Ipv6Addr;

/// A canonical origin and its host key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Origin {
    /// `scheme://host` or `scheme://host:port`, without a trailing slash.
    pub(crate) origin: String,
    /// `host` when the origin has no port or its port is 80 or 443, else `host:port`.
    pub(crate) host_key: String,
}

/// Why a value is not an origin (a `site.url_invalid` or `site.admin_url_invalid`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OriginError {
    /// No scheme: not an absolute URL.
    NotAbsolute,
    /// A scheme other than `http` and `https`.
    Scheme,
    /// No host after `scheme://`.
    NoHost,
    UserInfo,
    Query,
    Fragment,
    /// A path other than `` and `/`.
    Path,
    /// A host with a character outside ASCII.
    NonAscii,
    /// A host name or IPv6 literal that is not valid.
    Host,
    /// A port that is not a number from 0 to 65535.
    Port,
}

impl fmt::Display for OriginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OriginError::NotAbsolute => "it is not an absolute URL such as https://example.com",
            OriginError::Scheme => "its scheme is not http or https",
            OriginError::NoHost => "it has no host",
            OriginError::UserInfo => "it has user info; an origin has none",
            OriginError::Query => "it has a query; an origin has none",
            OriginError::Fragment => "it has a fragment; an origin has none",
            OriginError::Path => "it has a path; an origin has none",
            OriginError::NonAscii => {
                "its host is not ASCII; give an internationalized name in its xn-- form"
            }
            OriginError::Host => "its host is not a valid host name or IPv6 literal",
            OriginError::Port => "its port is not a number from 0 to 65535",
        })
    }
}

/// What a path in the value means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PathRule {
    /// The path MUST be empty or `/`: a site variable and `OXLEAF_ADMIN_URL`.
    Forbidden,
    /// A path is allowed and ignored: `APP_URL` only.
    Ignored,
}

/// Parses a value as an origin. `Ok(None)` is a value that counts as unset: empty after trimming
/// ASCII whitespace.
pub(crate) fn parse_origin(value: &str, path: PathRule) -> Result<Option<Origin>, OriginError> {
    // 1. Trim ASCII whitespace; an empty result counts as unset.
    let value = value.trim_matches(|character: char| character.is_ascii_whitespace());
    if value.is_empty() {
        return Ok(None);
    }

    // 2. An absolute URL whose scheme is http or https, compared without case.
    let (scheme, rest) = value.split_once(':').ok_or(OriginError::NotAbsolute)?;
    if !is_scheme(scheme) {
        return Err(OriginError::NotAbsolute);
    }
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return Err(OriginError::Scheme),
    };

    // 3. A host, and no user info, query or fragment; the path is empty or `/` unless allowed.
    let rest = rest.strip_prefix("//").ok_or(OriginError::NoHost)?;
    let authority_end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    if authority.is_empty() {
        return Err(OriginError::NoHost);
    }
    if tail.contains('#') {
        return Err(OriginError::Fragment);
    }
    if tail.contains('?') {
        return Err(OriginError::Query);
    }
    if tail.contains('\\') || (path == PathRule::Forbidden && !tail.is_empty() && tail != "/") {
        return Err(OriginError::Path);
    }
    if authority.contains('@') {
        return Err(OriginError::UserInfo);
    }
    if !authority.is_ascii() {
        return Err(OriginError::NonAscii);
    }
    let (host, port) = split_host_and_port(authority)?;

    // 4. An ASCII host, lowercased, without one trailing dot; an IPv6 literal keeps its brackets.
    let host = canonical_host(host)?;

    // 5. The scheme's default port is dropped.
    let port = match port {
        None | Some("") => None,
        Some(digits) => Some(parse_port(digits)?).filter(|&port| port != default_port),
    };

    Ok(Some(match port {
        None => Origin {
            origin: format!("{scheme}://{host}"),
            host_key: host,
        },
        Some(port) => Origin {
            origin: format!("{scheme}://{host}:{port}"),
            host_key: if port == 80 || port == 443 {
                host
            } else {
                format!("{host}:{port}")
            },
        },
    }))
}

/// `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )` (RFC 3986 3.1).
fn is_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

/// Splits `host[:port]` or `[ipv6][:port]`. The port is `None` without a colon and `Some("")`
/// after a colon with nothing behind it (no port, as in a browser).
fn split_host_and_port(authority: &str) -> Result<(&str, Option<&str>), OriginError> {
    if authority.starts_with('[') {
        let close = authority.find(']').ok_or(OriginError::Host)?;
        let (host, after) = authority.split_at(close + 1);
        return match after {
            "" => Ok((host, None)),
            _ => after
                .strip_prefix(':')
                .map(|port| (host, Some(port)))
                .ok_or(OriginError::Host),
        };
    }
    match authority.split_once(':') {
        None => Ok((authority, None)),
        Some((host, port)) => Ok((host, Some(port))),
    }
}

/// The canonical form of a host: lowercased, without one trailing dot; an IPv6 literal in its
/// bracketed, compressed form.
fn canonical_host(host: &str) -> Result<String, OriginError> {
    if let Some(literal) = host.strip_prefix('[') {
        let address = literal
            .strip_suffix(']')
            .and_then(|inner| inner.parse::<Ipv6Addr>().ok())
            .ok_or(OriginError::Host)?;
        return Ok(format!("[{address}]"));
    }
    if host.is_empty() {
        return Err(OriginError::NoHost);
    }
    let lowered = host.to_ascii_lowercase();
    let name = lowered.strip_suffix('.').unwrap_or(&lowered);
    let valid = !name.is_empty()
        && name.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        });
    if valid {
        Ok(name.to_owned())
    } else {
        Err(OriginError::Host)
    }
}

fn parse_port(digits: &str) -> Result<u16, OriginError> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(OriginError::Port);
    }
    // Leading zeros are allowed, as in a browser: `:0443` is 443.
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        return Ok(0);
    }
    trimmed.parse::<u16>().map_err(|_| OriginError::Port)
}

/// The route domain of a canonical origin: its host without the port, as the framework's route
/// domains compare hosts. `None` for a bracketed IPv6 literal, which a route domain cannot hold.
pub(crate) fn route_domain(origin: &str) -> Option<String> {
    let authority = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    if authority.is_empty() || authority.starts_with('[') {
        return None;
    }
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, _)| host);
    Some(host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_domain_is_the_host_without_its_port() {
        assert_eq!(
            route_domain("https://alpha.test").as_deref(),
            Some("alpha.test")
        );
        assert_eq!(
            route_domain("https://beta.test:8443").as_deref(),
            Some("beta.test")
        );
        assert_eq!(
            route_domain("http://127.0.0.1:8000").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(route_domain("http://[::1]:8000"), None);
        assert_eq!(route_domain(""), None);
    }

    fn origin(value: &str) -> (String, String) {
        let parsed = parse_origin(value, PathRule::Forbidden)
            .unwrap_or_else(|error| panic!("{value:?}: {error}"))
            .unwrap_or_else(|| panic!("{value:?} counts as unset"));
        (parsed.origin, parsed.host_key)
    }

    fn error(value: &str) -> OriginError {
        match parse_origin(value, PathRule::Forbidden) {
            Err(error) => error,
            Ok(parsed) => panic!("{value:?} parsed as {parsed:?}"),
        }
    }

    #[test]
    fn an_origin_is_canonical() {
        let cases = [
            ("https://alpha.test", "https://alpha.test", "alpha.test"),
            ("https://alpha.test/", "https://alpha.test", "alpha.test"),
            ("HTTPS://Beta.Test.:443/", "https://beta.test", "beta.test"),
            (
                "https://beta.test:8443",
                "https://beta.test:8443",
                "beta.test:8443",
            ),
            (
                "http://staging.alpha.test:8080",
                "http://staging.alpha.test:8080",
                "staging.alpha.test:8080",
            ),
            ("http://alpha.test:80", "http://alpha.test", "alpha.test"),
            (
                "http://localhost:8000",
                "http://localhost:8000",
                "localhost:8000",
            ),
            // The other scheme's default port stays in the origin but not in the host key.
            (
                "http://alpha.test:443",
                "http://alpha.test:443",
                "alpha.test",
            ),
            (
                "https://alpha.test:80",
                "https://alpha.test:80",
                "alpha.test",
            ),
            (
                "https://alpha.test:0443",
                "https://alpha.test",
                "alpha.test",
            ),
            ("https://alpha.test:", "https://alpha.test", "alpha.test"),
            (
                "  https://alpha.test \t\n",
                "https://alpha.test",
                "alpha.test",
            ),
            (
                "https://xn--lpha-loa.test",
                "https://xn--lpha-loa.test",
                "xn--lpha-loa.test",
            ),
            (
                "http://127.0.0.1:8000",
                "http://127.0.0.1:8000",
                "127.0.0.1:8000",
            ),
            ("https://[::1]", "https://[::1]", "[::1]"),
            (
                "https://[0:0:0:0:0:0:0:1]:8443/",
                "https://[::1]:8443",
                "[::1]:8443",
            ),
            ("http://[FE80::1]:443", "http://[fe80::1]:443", "[fe80::1]"),
        ];
        for (value, expected_origin, expected_key) in cases {
            assert_eq!(
                origin(value),
                (expected_origin.to_owned(), expected_key.to_owned()),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_value_that_is_empty_after_trimming_counts_as_unset() {
        for value in ["", "   ", "\t\n"] {
            assert_eq!(
                parse_origin(value, PathRule::Forbidden),
                Ok(None),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_value_that_is_no_origin_is_refused() {
        let cases = [
            ("alpha.test", OriginError::NotAbsolute),
            ("admin.test", OriginError::NotAbsolute),
            ("1http://alpha.test", OriginError::NotAbsolute),
            ("ftp://alpha.test", OriginError::Scheme),
            ("alpha.test:8080", OriginError::Scheme),
            ("https:alpha.test", OriginError::NoHost),
            ("https://", OriginError::NoHost),
            ("https:///alpha.test", OriginError::NoHost),
            ("https://alpha.test/shop", OriginError::Path),
            ("https://alpha.test//", OriginError::Path),
            ("https://alpha.test\\", OriginError::Path),
            ("https://alpha.test?x=1", OriginError::Query),
            ("https://alpha.test/?", OriginError::Query),
            ("https://alpha.test#top", OriginError::Fragment),
            ("https://user@alpha.test", OriginError::UserInfo),
            ("https://user:secret@alpha.test", OriginError::UserInfo),
            ("https://ålpha.test", OriginError::NonAscii),
            ("https://al pha.test", OriginError::Host),
            ("https://alpha..test", OriginError::Host),
            ("https://.", OriginError::Host),
            ("https://%61lpha.test", OriginError::Host),
            ("https://[::1", OriginError::Host),
            ("https://[nope]", OriginError::Host),
            ("https://[::1]x", OriginError::Host),
            ("https://alpha.test:99999", OriginError::Port),
            ("https://alpha.test:8x", OriginError::Port),
            ("https://alpha.test:80:80", OriginError::Port),
        ];
        for (value, expected) in cases {
            assert_eq!(error(value), expected, "{value:?}");
        }
    }

    #[test]
    fn a_path_is_ignored_only_where_it_is_allowed() {
        let parsed = parse_origin("https://app.test/base/", PathRule::Ignored)
            .expect("an origin")
            .expect("set");
        assert_eq!(parsed.origin, "https://app.test");
        assert_eq!(
            parse_origin("https://app.test/base?x", PathRule::Ignored),
            Err(OriginError::Query)
        );
        assert_eq!(error("https://app.test/base/"), OriginError::Path);
    }
}

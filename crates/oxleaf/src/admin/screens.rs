//! The screens of the admin: one row of the admin's URL scheme each, with its loader's fault target.

use std::collections::BTreeMap;

/// One screen of the admin.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Screen {
    /// The screen's name: `leaf.edit`.
    pub(crate) name: &'static str,
    /// The path under `/admin`, with `{name}` parameters.
    pub(crate) path: &'static str,
    /// The query parameters the screen reads.
    pub(crate) query: &'static [&'static str],
    /// The views the screen's props can be for.
    #[cfg_attr(
        not(feature = "testing"),
        expect(dead_code, reason = "only the generated contract lists the views")
    )]
    pub(crate) views: &'static [&'static str],
    /// Whether the screen needs no session.
    pub(crate) public: bool,
    /// The fault target of the screen's loader.
    pub(crate) fault: Option<&'static str>,
}

const fn screen(
    name: &'static str,
    path: &'static str,
    query: &'static [&'static str],
    views: &'static [&'static str],
    public: bool,
    fault: Option<&'static str>,
) -> Screen {
    Screen {
        name,
        path,
        query,
        views,
        public,
        fault,
    }
}

/// The screens, in the order of the admin's URL scheme. `not_found` matches every other path.
pub(crate) const SCREENS: &[Screen] = &[
    screen(
        "auth.login",
        "/login",
        &["redirect"],
        &["auth.login"],
        true,
        None,
    ),
    screen(
        "auth.forgot",
        "/forgot-password",
        &[],
        &["auth.forgot"],
        true,
        None,
    ),
    screen(
        "auth.reset",
        "/reset-password/",
        &[],
        &["auth.reset"],
        true,
        None,
    ),
    screen(
        "auth.invitation",
        "/invitation/",
        &[],
        &["auth.invitation"],
        true,
        None,
    ),
    screen("home", "/", &[], &[], false, None),
    screen("site.home", "/sites/{site}", &[], &[], false, None),
    screen(
        "panel",
        "/sites/{site}/panels/{panel}",
        &["q", "status", "sort", "page"],
        &["panel.list", "panel.tree"],
        false,
        Some("panel.load"),
    ),
    screen(
        "leaf.create",
        "/sites/{site}/leaves/new",
        &["type", "parent"],
        &["leaf.create"],
        false,
        None,
    ),
    screen(
        "leaf.edit",
        "/sites/{site}/leaves/{leafId}",
        &["tab", "preview", "device"],
        &["leaf.edit"],
        false,
        Some("leaf.load"),
    ),
    screen(
        "leaf.revisions",
        "/sites/{site}/leaves/{leafId}/revisions",
        &["compare"],
        &["leaf.revisions"],
        false,
        Some("revisions.load"),
    ),
    screen(
        "redirects",
        "/sites/{site}/redirects",
        &["q", "origin", "page"],
        &["resource.index"],
        false,
        Some("redirects.load"),
    ),
    screen(
        "assets",
        "/assets",
        &["folder", "view", "q", "type", "missing_alt", "page"],
        &["assets"],
        false,
        Some("assets.load"),
    ),
    screen(
        "asset.detail",
        "/assets/{assetId}",
        &[],
        &["asset.detail"],
        false,
        Some("asset.load"),
    ),
    screen(
        "trash",
        "/trash",
        &["kind", "group", "q", "page"],
        &["resource.index"],
        false,
        Some("trash.load"),
    ),
    screen(
        "users",
        "/users",
        &["q", "page"],
        &["resource.index"],
        false,
        Some("users.load"),
    ),
    screen(
        "user.invite",
        "/users/invite",
        &[],
        &["resource.form"],
        false,
        Some("users.load"),
    ),
    screen(
        "user.detail",
        "/users/{userId}",
        &["tab"],
        &["resource.detail"],
        false,
        Some("users.load"),
    ),
    screen("roles", "/roles", &[], &["resource.index"], false, None),
    screen(
        "role.detail",
        "/roles/{roleHandle}",
        &[],
        &["resource.detail"],
        false,
        None,
    ),
    screen(
        "audit",
        "/audit",
        &[
            "actor",
            "actor_type",
            "action",
            "site",
            "leaf",
            "from",
            "to",
            "page",
        ],
        &["resource.index"],
        false,
        Some("audit.load"),
    ),
    screen("account", "/account", &[], &["account"], false, None),
    screen(
        "account.tokens",
        "/account/tokens",
        &[],
        &["resource.index"],
        false,
        Some("tokens.load"),
    ),
    screen(
        "resource.index",
        "/{namespace}/{resource}",
        &["q", "sort", "page"],
        &["resource.index"],
        false,
        Some("resource.load"),
    ),
    screen(
        "resource.create",
        "/{namespace}/{resource}/new",
        &[],
        &["resource.form"],
        false,
        Some("resource.load"),
    ),
    screen(
        "resource.detail",
        "/{namespace}/{resource}/{recordId}",
        &["tab"],
        &["resource.detail"],
        false,
        Some("resource.load"),
    ),
    screen(
        "not_found",
        "/{*path}",
        &[],
        &["error.not_found"],
        false,
        None,
    ),
];

/// The screen with this name.
pub(crate) fn by_name(name: &str) -> Option<&'static Screen> {
    SCREENS.iter().find(|screen| screen.name == name)
}

/// A path matched to a screen, with the values of its parameters.
#[derive(Clone, Debug)]
pub(crate) struct Matched {
    pub(crate) screen: &'static Screen,
    pub(crate) params: BTreeMap<String, String>,
}

/// The screen of a path under `/admin` (`/sites/demo-en/panels/pages`), without the query.
/// `namespaces` are the registered extensions' namespaces: a path under `/{namespace}/…` matches a
/// resource screen only for one of them. `None` is the not-found screen. The revisions screen also
/// matches `/revisions/{n}`, with the parameter `n`.
pub(crate) fn match_path(path: &str, namespaces: &[&str]) -> Option<Matched> {
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let segments: Vec<&str> = match segments.as_slice() {
        [""] => Vec::new(),
        _ => segments,
    };
    let mut best: Option<(usize, Matched)> = None;
    let extra = revisions_with_number();
    for screen in SCREENS.iter().chain(std::iter::once(&extra)) {
        if screen.name == "not_found" {
            continue;
        }
        let Some(params) = match_pattern(screen.path, &segments, path.ends_with('/')) else {
            continue;
        };
        if let Some(namespace) = params.get("namespace")
            && !namespaces.contains(&namespace.as_str())
        {
            continue;
        }
        let statics = screen
            .path
            .split('/')
            .filter(|segment| !segment.is_empty() && !segment.starts_with('{'))
            .count();
        if best.as_ref().is_none_or(|(score, _)| statics > *score) {
            let screen = by_name(screen.name).unwrap_or(screen_ref(screen));
            best = Some((statics, Matched { screen, params }));
        }
    }
    best.map(|(_, matched)| matched)
}

/// The revisions screen's second URL, `/revisions/{n}`.
const fn revisions_with_number() -> Screen {
    screen(
        "leaf.revisions",
        "/sites/{site}/leaves/{leafId}/revisions/{n}",
        &["compare"],
        &["leaf.revisions"],
        false,
        Some("revisions.load"),
    )
}

fn screen_ref(screen: &Screen) -> &'static Screen {
    by_name(screen.name).unwrap_or(&SCREENS[0])
}

/// The parameters of a pattern that matches the segments. A pattern that ends with `/` matches only
/// a path that ends with `/`, and one that does not only a path that does not; the empty pattern
/// (`/`) matches `/admin` and `/admin/`.
fn match_pattern(
    pattern: &str,
    segments: &[&str],
    trailing_slash: bool,
) -> Option<BTreeMap<String, String>> {
    let wants_slash = pattern.len() > 1 && pattern.ends_with('/');
    let parts: Vec<&str> = pattern
        .trim_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let segments: Vec<&str> = if wants_slash || (parts.is_empty() && trailing_slash) {
        segments
            .iter()
            .copied()
            .filter(|segment| !segment.is_empty())
            .collect()
    } else {
        segments.to_vec()
    };
    if parts.len() != segments.len() || (pattern.len() > 1 && wants_slash != trailing_slash) {
        return None;
    }
    let mut params = BTreeMap::new();
    for (part, segment) in parts.iter().zip(segments.iter()) {
        if segment.is_empty() {
            return None;
        }
        match part
            .strip_prefix('{')
            .and_then(|part| part.strip_suffix('}'))
        {
            Some(name) => {
                let value = percent_decode(segment)?;
                params.insert(name.to_owned(), value);
            }
            None if part == segment => {}
            None => return None,
        }
    }
    Some(params)
}

/// A path segment with its percent-escapes decoded; `None` when it does not decode to UTF-8 or
/// holds a separator, so an encoded `/` never splits a parameter.
fn percent_decode(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = segment.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    let text = String::from_utf8(out).ok()?;
    (!text.contains(['/', '\\', '\0'])).then_some(text)
}

/// The query string as a map of its parameters: the first value of each name, decoded.
pub(crate) fn parse_query(query: Option<&str>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for pair in query.unwrap_or_default().split('&') {
        if pair.is_empty() {
            continue;
        }
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let decode = |text: &str| percent_decode_query(&text.replace('+', " "));
        if let (Some(name), Some(value)) = (decode(name), decode(value)) {
            out.entry(name).or_insert(value);
        }
    }
    out
}

fn percent_decode_query(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The screens as the generated contract holds them, by name.
#[cfg(feature = "testing")]
pub(crate) fn contract_screens() -> serde_json::Value {
    use serde_json::{Value, json};

    let mut out = serde_json::Map::new();
    for screen in SCREENS {
        out.insert(
            screen.name.to_owned(),
            json!({
                "path": screen.path,
                "query": screen.query,
                "views": screen.views,
                "public": screen.public,
                "fault": screen.fault,
            }),
        );
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(path: &str) -> Option<&'static str> {
        match_path(path, &["shop"]).map(|matched| matched.screen.name)
    }

    #[test]
    fn paths_match_the_most_specific_screen() {
        assert_eq!(name("/"), Some("home"));
        assert_eq!(name(""), Some("home"));
        assert_eq!(name("/login"), Some("auth.login"));
        assert_eq!(name("/reset-password/"), Some("auth.reset"));
        assert_eq!(name("/reset-password"), None);
        assert_eq!(name("/sites/demo-en"), Some("site.home"));
        assert_eq!(name("/sites/demo-en/leaves/new"), Some("leaf.create"));
        assert_eq!(name("/sites/demo-en/leaves/abc"), Some("leaf.edit"));
        assert_eq!(
            name("/sites/demo-en/leaves/abc/revisions"),
            Some("leaf.revisions")
        );
        assert_eq!(
            name("/sites/demo-en/leaves/abc/revisions/4"),
            Some("leaf.revisions")
        );
        assert_eq!(name("/users/invite"), Some("user.invite"));
        assert_eq!(name("/users/u1"), Some("user.detail"));
        assert_eq!(name("/account/tokens"), Some("account.tokens"));
        assert_eq!(name("/shop/products"), Some("resource.index"));
        assert_eq!(name("/shop/products/new"), Some("resource.create"));
        assert_eq!(name("/shop/products/p1"), Some("resource.detail"));
        assert_eq!(name("/nope/products"), None);
        assert_eq!(name("/does-not-exist"), None);
        assert_eq!(name("/sites//panels/x"), None);
        assert_eq!(name("/sites/a%2Fb"), None);
    }

    #[test]
    fn a_query_keeps_the_first_value_of_each_name() {
        let query = parse_query(Some("page=2&q=a+b%21&page=3&flag"));

        assert_eq!(query.get("page").map(String::as_str), Some("2"));
        assert_eq!(query.get("q").map(String::as_str), Some("a b!"));
        assert_eq!(query.get("flag").map(String::as_str), Some(""));
    }
}

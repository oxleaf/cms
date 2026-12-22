//! The providers of the `embed` field type: which video a URL names, read from the URL alone, so a
//! save never needs the network (content-model.md 6.14).
//!
//! The registry is closed: YouTube and Vimeo. A URL names a video when its scheme is HTTP or HTTPS,
//! its host is one of the provider's, and its path and query give the video's identifier; a start
//! time and Vimeo's unlisted hash come along when the URL has them.

use url::Url;

/// The most seconds a start time may have: one day.
pub(crate) const MAX_START: u32 = 86_400;

/// A video a URL names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Parsed {
    /// The provider's handle: `youtube` or `vimeo`.
    pub(crate) provider: &'static str,
    /// The video's identifier at the provider.
    pub(crate) id: String,
    /// Vimeo's hash of an unlisted video; `None` for a public one and for YouTube.
    pub(crate) hash: Option<String>,
    /// The start time in seconds, when the URL gives one.
    pub(crate) start: Option<u32>,
}

impl Parsed {
    /// The canonical URL of the video: the one the value stores.
    pub(crate) fn url(&self) -> String {
        canonical_url(self.provider, &self.id, self.hash.as_deref())
    }
}

/// The handles of the providers, in registry order.
pub const PROVIDERS: [&str; 2] = ["youtube", "vimeo"];

/// The origins of the providers' players, in registry order. A page that shows an embed may frame
/// these.
pub(crate) const PLAYER_ORIGINS: [&str; 2] = [
    "https://www.youtube-nocookie.com",
    "https://player.vimeo.com",
];

/// The canonical URL of a provider's video; `None`-free because the provider is one of
/// [`PROVIDERS`].
pub(crate) fn canonical_url(provider: &str, id: &str, hash: Option<&str>) -> String {
    match (provider, hash) {
        ("vimeo", Some(hash)) => format!("https://vimeo.com/{id}/{hash}"),
        ("vimeo", None) => format!("https://vimeo.com/{id}"),
        _ => format!("https://www.youtube.com/watch?v={id}"),
    }
}

/// The video a URL names, or `None` when no provider knows it.
pub(crate) fn parse(input: &str) -> Option<Parsed> {
    let url = Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    match host {
        "youtube.com"
        | "m.youtube.com"
        | "music.youtube.com"
        | "youtube-nocookie.com"
        | "youtu.be" => youtube(&url, host == "youtu.be"),
        "vimeo.com" | "player.vimeo.com" => vimeo(&url),
        _ => None,
    }
}

fn segments(url: &Url) -> Vec<&str> {
    url.path_segments()
        .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
        .unwrap_or_default()
}

fn query<'a>(url: &'a Url, name: &str) -> Option<std::borrow::Cow<'a, str>> {
    url.query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// A YouTube URL: `youtu.be/ID`, `/watch?v=ID`, `/embed/ID`, `/shorts/ID`, `/live/ID` or `/v/ID`;
/// the start from `t` or `start`.
fn youtube(url: &Url, short: bool) -> Option<Parsed> {
    let segments = segments(url);
    let id = if short {
        segments.first().map(|id| (*id).to_owned())
    } else {
        match segments.as_slice() {
            ["watch"] => query(url, "v").map(|id| id.into_owned()),
            ["embed" | "shorts" | "live" | "v", id, ..] => Some((*id).to_owned()),
            _ => None,
        }
    }?;
    let valid = id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return None;
    }
    let start = query(url, "t")
        .or_else(|| query(url, "start"))
        .and_then(|value| seconds(&value));
    Some(Parsed {
        provider: "youtube",
        id,
        hash: None,
        start,
    })
}

/// A Vimeo URL: `vimeo.com/ID`, `vimeo.com/ID/HASH`, `player.vimeo.com/video/ID?h=HASH`, and a
/// video in a channel, group or showcase; the start from `#t=`.
fn vimeo(url: &Url) -> Option<Parsed> {
    let segments = segments(url);
    let numeric = |text: &str| {
        !text.is_empty() && text.len() <= 12 && text.bytes().all(|byte| byte.is_ascii_digit())
    };
    let hex = |text: &str| {
        (6..=32).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    let (id, hash) = match segments.as_slice() {
        ["video", id, ..] => (*id, query(url, "h").map(|hash| hash.into_owned())),
        ["channels", _, id] | ["groups", _, "videos", id] | ["showcase", _, "video", id] => {
            (*id, None)
        }
        [id, hash] if numeric(id) && hex(hash) => (*id, Some((*hash).to_owned())),
        [id] => (*id, None),
        _ => return None,
    };
    if !numeric(id) || hash.as_deref().is_some_and(|hash| !hex(hash)) {
        return None;
    }
    let start = url
        .fragment()
        .and_then(|fragment| fragment.strip_prefix("t="))
        .and_then(seconds);
    Some(Parsed {
        provider: "vimeo",
        id: id.to_owned(),
        hash: hash.map(|hash| hash.to_ascii_lowercase()),
        start,
    })
}

/// Seconds from `90`, `90s`, `1m30s` or `1h2m3s`; `None` for anything else or above a day.
fn seconds(text: &str) -> Option<u32> {
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        return text.parse::<u32>().ok().filter(|value| *value <= MAX_START);
    }
    let mut total: u32 = 0;
    let mut number = String::new();
    for character in text.chars() {
        match character {
            '0'..='9' => number.push(character),
            'h' | 'm' | 's' if !number.is_empty() => {
                let value: u32 = number.parse().ok()?;
                let factor = match character {
                    'h' => 3_600,
                    'm' => 60,
                    _ => 1,
                };
                total = total.checked_add(value.checked_mul(factor)?)?;
                number.clear();
            }
            _ => return None,
        }
    }
    (number.is_empty() && total <= MAX_START).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(url: &str) -> (&'static str, String, Option<String>, Option<u32>) {
        let parsed = parse(url).unwrap_or_else(|| panic!("{url} names no video"));
        (parsed.provider, parsed.id, parsed.hash, parsed.start)
    }

    #[test]
    fn youtube_urls_name_their_video_and_start() {
        let id = "dQw4w9WgXcQ".to_owned();
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ&feature=share",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            "https://youtube.com/shorts/dQw4w9WgXcQ",
            "http://www.youtube.com/live/dQw4w9WgXcQ",
        ] {
            assert_eq!(named(url), ("youtube", id.clone(), None, None), "{url}");
        }
        assert_eq!(named("https://youtu.be/dQw4w9WgXcQ?t=90").3, Some(90));
        assert_eq!(
            named("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m30s").3,
            Some(90)
        );
        assert_eq!(
            parse("https://youtu.be/dQw4w9WgXcQ").map(|parsed| parsed.url()),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_owned())
        );
    }

    #[test]
    fn vimeo_urls_name_their_video_hash_and_start() {
        assert_eq!(
            named("https://vimeo.com/76979871"),
            ("vimeo", "76979871".to_owned(), None, None)
        );
        assert_eq!(
            named("https://vimeo.com/76979871/8272103f6e#t=45s").2,
            Some("8272103f6e".to_owned())
        );
        assert_eq!(named("https://vimeo.com/76979871#t=45s").3, Some(45));
        assert_eq!(
            named("https://player.vimeo.com/video/76979871?h=8272103f6e").2,
            Some("8272103f6e".to_owned())
        );
        assert_eq!(
            named("https://vimeo.com/channels/staffpicks/76979871").1,
            "76979871"
        );
        assert_eq!(
            parse("https://vimeo.com/76979871/8272103f6e").map(|parsed| parsed.url()),
            Some("https://vimeo.com/76979871/8272103f6e".to_owned())
        );
    }

    #[test]
    fn other_urls_name_no_video() {
        for url in [
            "",
            "not a url",
            "ftp://youtu.be/dQw4w9WgXcQ",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/channel/UC123",
            "https://vimeo.com/about",
            "https://vimeo.com/76979871/not-a-hash",
            "https://evil.example/youtu.be/dQw4w9WgXcQ",
        ] {
            assert!(parse(url).is_none(), "{url}");
        }
    }
}

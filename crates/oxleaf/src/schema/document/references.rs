//! The input rules of the reference field types: relation, asset, link and embed.
//!
//! Each normalizer returns the canonical stored value, the shape `read` returns (identifiers in
//! lowercase, a link with only the members of its type), or `None` when the input does not have the
//! field type's shape. It reports the save-tier problems of the value once each, in the order of
//! the field type's rules, and the string rule last. `refs` is asked only for the type of a target;
//! a target it does not know is stored without a problem.
//!
//! The link object (`parse_link`), the URL rule (`valid_url`), the phone rule (`valid_phone`) and
//! the target rules (`target_problem`, `Check::non_routable`) are crate-private so that the link
//! marks of rich text use the same code: a link field and a link mark can never disagree. The same
//! goes for an embed field and an `embed` node (`embed_value` and the checks after it).

use std::collections::HashSet;

use serde_json::{Map, Value};
use url::Url;
use uuid::Uuid;

use super::apply::{Check, has_control_character};
use super::read;
use crate::id::{AssetId, LeafId};
use crate::schema::description::{AssetKind, LinkType};
use crate::schema::messages::{
    ASSET_TYPE, BLOCKS_MAX, CONTROL_CHARACTER, DUPLICATE, EMAIL, EMBED_PROVIDER, EMBED_TITLE,
    LINK_TYPE, MAX_CHOICES, MAX_LENGTH, PHONE, TARGET_TYPE, TYPE, URL, URL_SUFFIX,
};
use crate::schema::path::FieldPath;
use crate::schema::problem::{Problem, Tier};
use crate::schema::rich_text::URL_SCHEMES;
use crate::schema::values::{Email, Embed, EmbedStatus, Link, Poster, PosterSource};

/// The most characters (code points) a valid URL has.
pub(crate) const MAX_URL_CHARS: usize = 2_048;

/// The most characters (code points) the `text` of a link field has.
pub(crate) const MAX_LINK_TEXT_CHARS: u32 = 200;

/// The fewest and the most digits of a valid phone number.
const PHONE_DIGITS: std::ops::RangeInclusive<usize> = 6..=20;

impl Check<'_> {
    /// Relation: a UUID string in any letter case, stored in lowercase, or `null`; a multiple
    /// relation takes an array of them, `null` becoming `[]`. Rules, in this order: a string that
    /// is not a UUID (`validation.type`), the same leaf twice (`validation.duplicate`), more leaves
    /// than `max` (`validation.maxChoices` `{ max }`), a target that `refs` knows and whose content
    /// type is not in `to` (`validation.targetType`).
    pub(crate) fn relation(
        &mut self,
        to: &[String],
        multiple: bool,
        max: Option<u32>,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        let refs = self.refs;
        let wrong_target = |id: Uuid| {
            LeafId::from_uuid(id)
                .ok()
                .and_then(|id| refs.leaf(id))
                .is_some_and(|facts| !to.contains(&facts.content_type))
        };
        let keys = Keys {
            max: MAX_CHOICES,
            target: TARGET_TYPE,
        };
        self.identifiers(keys, multiple, max, input, path, wrong_target)
    }

    /// Asset: as a relation. Rules, in this order: not a UUID (`validation.type`), the same asset
    /// twice (`validation.duplicate`), more assets than `max` (`blocks.max` `{ max }`), an asset
    /// that `refs` knows and whose kind is not in a non-empty `accept` (`validation.assetType`).
    pub(crate) fn asset(
        &mut self,
        accept: &[AssetKind],
        multiple: bool,
        max: Option<u32>,
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        let refs = self.refs;
        let wrong_target = |id: Uuid| {
            !accept.is_empty()
                && AssetId::from_uuid(id)
                    .ok()
                    .and_then(|id| refs.asset(id))
                    .is_some_and(|facts| !accept.contains(&facts.kind))
        };
        let keys = Keys {
            max: BLOCKS_MAX,
            target: ASSET_TYPE,
        };
        self.identifiers(keys, multiple, max, input, path, wrong_target)
    }

    /// The input rule that relation and asset fields share. A single field takes a string or
    /// `null`; anything else is the wrong JSON type and only `validation.type`. A multiple field
    /// takes an array or `null`; an element that is not a UUID string is `validation.type`, and
    /// the other rules still look at the elements that are: duplicates (compared as identifiers,
    /// so after lowercasing), their count against `max`, and their targets. Every key at most
    /// once per value, then the string rule over every string element.
    fn identifiers(
        &mut self,
        keys: Keys,
        multiple: bool,
        max: Option<u32>,
        input: &Value,
        path: &FieldPath,
        wrong_target: impl Fn(Uuid) -> bool,
    ) -> Option<Value> {
        let elements = match (multiple, input) {
            (false, Value::Null) => return Some(Value::Null),
            (true, Value::Null) => return Some(Value::Array(Vec::new())),
            (false, Value::String(_)) => std::slice::from_ref(input),
            (true, Value::Array(elements)) => elements.as_slice(),
            _ => {
                self.invalid(path, TYPE);
                return None;
            }
        };
        let ids: Vec<Uuid> = elements.iter().filter_map(read::identifier).collect();
        let malformed = ids.len() < elements.len();

        if malformed {
            self.invalid(path, TYPE);
        }
        let mut seen = HashSet::new();
        if !ids.iter().all(|id| seen.insert(*id)) {
            self.invalid(path, DUPLICATE);
        }
        if let Some(max) = max
            && ids.len() > max as usize
        {
            self.report(Problem::new(path.clone(), keys.max, Tier::Save).with("max", max));
        }
        if ids.iter().any(|id| wrong_target(*id)) {
            self.invalid(path, keys.target);
        }
        if elements
            .iter()
            .filter_map(Value::as_str)
            .any(has_control_character)
        {
            self.invalid(path, CONTROL_CHARACTER);
        }

        if malformed {
            None
        } else if multiple {
            Some(Value::Array(
                ids.iter().map(read::identifier_value).collect(),
            ))
        } else {
            Some(ids.first().map_or(Value::Null, read::identifier_value))
        }
    }

    /// Link: `null`, or a link object stored in its canonical form: only the members of its type,
    /// `text` always present, `""` as `null`, targets trimmed, and a link
    /// without a target stored as `null`. Rules, in this order, all at the field's path:
    /// not a link object (`validation.type`, and nothing else), a type outside `link_types`
    /// (`validation.linkType`), then for a complete link its target rule (`validation.url`,
    /// `validation.urlSuffix`, `validation.email` or `validation.phone`), a `text` longer than 200 characters
    /// (`validation.maxLength` `{ max: 200 }`), a `page` link to a leaf that `refs` knows as
    /// non-routable (`validation.targetType`), and the string rule.
    pub(crate) fn link(
        &mut self,
        link_types: &[LinkType],
        input: &Value,
        path: &FieldPath,
    ) -> Option<Value> {
        let parsed = match input {
            Value::Null => return Some(Value::Null),
            Value::Object(object) => parse_link(object, true),
            _ => LinkInput::Malformed,
        };
        let (link_type, link) = match parsed {
            LinkInput::Malformed => {
                self.invalid(path, TYPE);
                return None;
            }
            LinkInput::Incomplete(link_type) => (link_type, None),
            LinkInput::Complete(link) => (type_of(&link), Some(link)),
        };

        if !link_types.contains(&link_type) {
            self.invalid(path, LINK_TYPE);
        }
        // A link is complete or absent. The members of an incomplete link are dropped, so no other
        // rule looks at them.
        let Some(link) = link else {
            return Some(Value::Null);
        };
        if let Some(key) = target_problem(&link) {
            self.invalid(path, key);
        }
        let [target, text] = strings(&link);
        if text.is_some_and(|text| text.chars().count() > MAX_LINK_TEXT_CHARS as usize) {
            self.report(
                Problem::new(path.clone(), MAX_LENGTH, Tier::Save).with("max", MAX_LINK_TEXT_CHARS),
            );
        }
        if let Link::Page { leaf, .. } = &link
            && self.non_routable(*leaf)
        {
            self.invalid(path, TARGET_TYPE);
        }
        if [target, text]
            .into_iter()
            .flatten()
            .any(has_control_character)
        {
            self.invalid(path, CONTROL_CHARACTER);
        }
        Some(link.write())
    }

    /// Embed: `null`, or an object whose `url` names a video of a known provider. The provider,
    /// identifier, hash, start and canonical URL come from the URL (a given `start` wins); `title`
    /// and `caption` are trimmed, an empty caption is `null`; `poster` is an asset identifier (a
    /// custom poster) or `{ asset, source }`; `aspect_ratio`, `duration`, `status` and `fetched_at`
    /// are kept when they fit and default otherwise. Every other member is dropped. Rules, in this
    /// order: the wrong JSON type (`validation.type`), a URL no provider knows
    /// (`validation.embedProvider`), a title over 200 or a caption over 500 characters
    /// (`validation.maxLength`), a poster asset `refs` knows that is no image
    /// (`validation.assetType`), a control character (`validation.controlCharacter`), and at the
    /// publish tier an empty title (`validation.embedTitle`).
    pub(crate) fn embed(&mut self, input: &Value, path: &FieldPath) -> Option<Value> {
        let object = match input {
            Value::Null => return Some(Value::Null),
            Value::Object(object) => object,
            _ => {
                self.invalid(path, TYPE);
                return None;
            }
        };
        let embed = match embed_value(object) {
            Ok(embed) => embed,
            Err(key) => {
                self.invalid(path, key);
                return None;
            }
        };
        for (key, max) in too_long(&embed) {
            self.report(Problem::new(path.clone(), key, Tier::Save).with("max", max));
        }
        if self.poster_is_no_image(&embed) {
            self.invalid(path, ASSET_TYPE);
        }
        if holds_control_character(&embed) {
            self.invalid(path, CONTROL_CHARACTER);
        }
        if embed.title.is_empty() {
            self.report(Problem::new(path.clone(), EMBED_TITLE, Tier::Publish));
        }
        Some(embed.write())
    }

    /// Whether the embed's poster is an asset `refs` knows as something else than an image.
    pub(crate) fn poster_is_no_image(&self, embed: &Embed) -> bool {
        embed
            .poster
            .and_then(|poster| self.refs.asset(poster.asset))
            .is_some_and(|facts| facts.kind != AssetKind::Image)
    }

    /// Whether `refs` knows the leaf and the description knows its content type as non-routable: a
    /// `page` link may not point at it. A leaf of a content type the description does not know is
    /// not known as non-routable.
    pub(crate) fn non_routable(&self, leaf: LeafId) -> bool {
        self.refs
            .leaf(leaf)
            .and_then(|facts| self.description.content_type(&facts.content_type))
            .is_some_and(|def| !def.routable)
    }
}

/// The most characters of an embed's title.
pub(crate) const MAX_EMBED_TITLE: usize = 200;

/// The most characters of an embed's caption.
const MAX_EMBED_CAPTION: usize = 500;

/// The embed that an input object names, in its canonical form: the value of an embed field and the
/// attributes of an `embed` node in rich text.
///
/// # Errors
///
/// The message key of the save-tier rule that leaves no canonical form: `validation.type` for a
/// member of the wrong JSON type or form, `validation.embedProvider` for a URL that names no video
/// of a known provider.
pub(crate) fn embed_value(object: &Map<String, Value>) -> Result<Embed, &'static str> {
    let given = |member: &str| object.get(member).filter(|value| !value.is_null());
    let text = |member: &str| -> Result<Option<String>, &'static str> {
        match given(member) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(read::trim_blank(text).to_owned())),
            Some(_) => Err(TYPE),
        }
    };
    let count = |member: &str, max: u32| -> Result<Option<u32>, &'static str> {
        given(member)
            .map(|value| {
                value
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .filter(|value| *value <= max)
                    .ok_or(TYPE)
            })
            .transpose()
    };
    let url = text("url")?.unwrap_or_default();
    let title = text("title")?.unwrap_or_default();
    let caption = text("caption")?.filter(|caption| !caption.is_empty());
    let start = count("start", crate::schema::embed::MAX_START)?;
    let duration = count("duration", u32::MAX)?;
    let aspect_ratio = match text("aspect_ratio")? {
        None => read::DEFAULT_ASPECT_RATIO.to_owned(),
        Some(ratio) if read::aspect_ratio(&ratio) => ratio,
        Some(_) => return Err(TYPE),
    };
    let poster = given("poster")
        .map(|poster| poster_input(poster).ok_or(TYPE))
        .transpose()?;
    let status = text("status")?
        .map(|status| EmbedStatus::from_wire(&status).ok_or(TYPE))
        .transpose()?
        .unwrap_or(EmbedStatus::Pending);
    let fetched_at = text("fetched_at")?
        .map(|at| crate::time::parse(&at).map_err(|_| TYPE))
        .transpose()?;
    // The last rule: a value of the wrong form gets only `validation.type`.
    let video = crate::schema::embed::parse(&url).ok_or(EMBED_PROVIDER)?;
    Ok(Embed {
        provider: video.provider.to_owned(),
        url: video.url(),
        start: start.or(video.start),
        id: video.id,
        hash: video.hash,
        title,
        caption,
        aspect_ratio,
        duration,
        poster,
        status,
        fetched_at,
    })
}

/// The texts of an embed over their maximum: the message key and the maximum, title first.
pub(crate) fn too_long(embed: &Embed) -> impl Iterator<Item = (&'static str, usize)> {
    [
        (embed.title.chars().count(), MAX_EMBED_TITLE),
        (
            embed
                .caption
                .as_deref()
                .map_or(0, |caption| caption.chars().count()),
            MAX_EMBED_CAPTION,
        ),
    ]
    .into_iter()
    .filter(|(length, max)| length > max)
    .map(|(_, max)| (MAX_LENGTH, max))
}

/// Whether the title or caption of an embed holds a character the string rule forbids.
pub(crate) fn holds_control_character(embed: &Embed) -> bool {
    has_control_character(&embed.title)
        || embed.caption.as_deref().is_some_and(has_control_character)
}

/// The read form of the embed that a stored `embed` node holds; `None` for one that a write would
/// refuse.
pub(crate) fn stored_embed(stored: &Value) -> Option<Embed> {
    let embed = embed_value(read::embed(stored)??.write().as_object()?).ok()?;
    let valid = too_long(&embed).next().is_none() && !holds_control_character(&embed);
    valid.then_some(embed)
}

/// The `poster` of an embed input that is not `null`: an asset identifier (the editor's own
/// poster) or `{ asset, source }` with `source` `provider` or `custom` (default `custom`); `None`
/// for any other form. The save tier's reference lookup reads it with this rule too
/// (`SchemaDescription::input_references`), so the lookup and the check see the same poster.
pub(crate) fn poster_input(value: &Value) -> Option<Poster> {
    match value {
        Value::String(id) => Some(Poster {
            asset: AssetId::from_uuid(Uuid::parse_str(id).ok()?).ok()?,
            source: PosterSource::Custom,
        }),
        Value::Object(poster) => Some(Poster {
            asset: AssetId::from_uuid(Uuid::parse_str(poster.get("asset")?.as_str()?).ok()?)
                .ok()?,
            source: match poster.get("source").and_then(Value::as_str) {
                None | Some("custom") => PosterSource::Custom,
                Some("provider") => PosterSource::Provider,
                Some(_) => return None,
            },
        }),
        _ => None,
    }
}

/// The message keys that tell a relation from an asset field.
#[derive(Clone, Copy)]
struct Keys {
    /// More targets than `max`.
    max: &'static str,
    /// A target of a type the field does not take.
    target: &'static str,
}

/// A link object read as input.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum LinkInput {
    /// A missing or unknown type, malformed identifier or member of the wrong JSON type.
    Malformed,
    /// A link of this type whose target member is missing, `null` or `""` after trimming: it is
    /// stored as `null`.
    Incomplete(LinkType),
    /// A complete link in its canonical form. Its target has not been checked by its rule yet
    /// (`target_problem`).
    Complete(Link),
}

/// Reads a link object: only the members of its type are looked at, every other member is dropped.
/// `with_text` says whether `text` is one of its members: a link field has it, a rich text link
/// mark does not, and there `text` is dropped like any other member. `text` `""` becomes `null`;
/// `new_tab` missing means `false`; `leaf` and `asset` follow the input rule of a reference (any letter case,
/// stored in lowercase); `suffix`, `url`, `email` and `phone` lose their leading and trailing tabs, line
/// breaks and spaces.
pub(crate) fn parse_link(object: &Map<String, Value>, with_text: bool) -> LinkInput {
    let Some(link_type) = object
        .get("type")
        .and_then(Value::as_str)
        .and_then(LinkType::from_wire)
    else {
        return LinkInput::Malformed;
    };
    let text = match object.get("text") {
        Some(Value::String(text)) if with_text => (!text.is_empty()).then(|| text.clone()),
        Some(Value::Null) | None => None,
        Some(_) if !with_text => None,
        Some(_) => return LinkInput::Malformed,
    };

    let new_tab = match (link_type, object.get("new_tab")) {
        (LinkType::Page | LinkType::Asset | LinkType::Url, Some(Value::Bool(new_tab))) => *new_tab,
        (LinkType::Page | LinkType::Asset | LinkType::Url, Some(_)) => return LinkInput::Malformed,
        _ => false,
    };

    let link = match link_type {
        LinkType::Page => {
            let Some(suffix) = target(object, "suffix") else {
                return LinkInput::Malformed;
            };
            match reference(object.get("leaf"), |id| LeafId::from_uuid(id).ok()) {
                Some(leaf) => leaf.map(|leaf| Link::Page {
                    leaf,
                    suffix,
                    new_tab,
                    text,
                }),
                None => return LinkInput::Malformed,
            }
        }
        LinkType::Asset => match reference(object.get("asset"), |id| AssetId::from_uuid(id).ok()) {
            Some(asset) => asset.map(|asset| Link::Asset {
                asset,
                new_tab,
                text,
            }),
            None => return LinkInput::Malformed,
        },
        LinkType::Url => match target(object, "url") {
            Some(url) => url.map(|url| Link::Url { url, new_tab, text }),
            None => return LinkInput::Malformed,
        },
        LinkType::Email => match target(object, "email") {
            Some(email) => email.map(|email| Link::Email { email, text }),
            None => return LinkInput::Malformed,
        },
        LinkType::Phone => match target(object, "phone") {
            Some(phone) => phone.map(|phone| Link::Phone { phone, text }),
            None => return LinkInput::Malformed,
        },
    };
    link.map_or(LinkInput::Incomplete(link_type), LinkInput::Complete)
}

/// Missing, null and empty references are incomplete. A malformed identifier fails the input.
fn reference<T>(value: Option<&Value>, parse: impl FnOnce(Uuid) -> Option<T>) -> Option<Option<T>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(id)) if id.is_empty() => Some(None),
        Some(value) => read::identifier(value).and_then(parse).map(Some),
    }
}

/// A string member of a link object: `Some(Some(target))` for a string,
/// without its leading and trailing tabs, line breaks and spaces; `Some(None)` when it is
/// missing, `null` or `""` after trimming; `None` for any other JSON type.
fn target(object: &Map<String, Value>, member: &str) -> Option<Option<String>> {
    match object.get(member) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => {
            let trimmed = read::trim_blank(text);
            Some((!trimmed.is_empty()).then(|| trimmed.to_owned()))
        }
        Some(_) => None,
    }
}

/// The type of a link.
pub(crate) fn type_of(link: &Link) -> LinkType {
    match link {
        Link::Page { .. } => LinkType::Page,
        Link::Asset { .. } => LinkType::Asset,
        Link::Url { .. } => LinkType::Url,
        Link::Email { .. } => LinkType::Email,
        Link::Phone { .. } => LinkType::Phone,
    }
}

/// The link's target or suffix and its text, excluding identifiers.
fn strings(link: &Link) -> [Option<&str>; 2] {
    match link {
        Link::Page { suffix, text, .. } => [suffix.as_deref(), text.as_deref()],
        Link::Asset { text, .. } => [None, text.as_deref()],
        Link::Url { url, text, .. } => [Some(url), text.as_deref()],
        Link::Email { email, text } => [Some(email), text.as_deref()],
        Link::Phone { phone, text } => [Some(phone), text.as_deref()],
    }
}

/// Checks a page suffix or the target of a URL, email or phone link. A page's leaf is
/// checked separately against `refs` (`Check::non_routable`).
pub(crate) fn target_problem(link: &Link) -> Option<&'static str> {
    match link {
        Link::Page { suffix, .. } => suffix
            .as_deref()
            .is_some_and(|text| !valid_suffix(text))
            .then_some(URL_SUFFIX),
        Link::Asset { .. } => None,
        Link::Url { url, .. } => (!valid_url(url)).then_some(URL),
        Link::Email { email, .. } => Email::try_from(email.as_str()).is_err().then_some(EMAIL),
        Link::Phone { phone, .. } => (!valid_phone(phone)).then_some(PHONE),
    }
}

/// A page suffix can only add a non-empty fragment or query. The route stays with the leaf.
pub(crate) fn valid_suffix(text: &str) -> bool {
    text.starts_with(['#', '?']) && text.len() > 1 && valid_url_chars(text)
}

fn valid_url_chars(text: &str) -> bool {
    text.chars().count() <= MAX_URL_CHARS
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A same-page fragment, or a URL that has already lost its leading and trailing blanks: at most 2,048
/// characters, no whitespace or control character, `http://` or `https://` at the start (ASCII
/// letters in any case), and the WHATWG URL parser gives a URL with a non-empty host. The URL is
/// stored as entered, never as the parser serializes it.
///
/// The schemes are those of the catalogue's `url_schemes`, so the description tells the admin
/// exactly the list the server checks, for link fields and link marks alike.
pub(crate) fn valid_url(text: &str) -> bool {
    if text.starts_with('#') {
        return valid_suffix(text);
    }
    let starts_with = |scheme: &str| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            && text.get(scheme.len()..scheme.len() + 3) == Some("://")
    };
    valid_url_chars(text)
        && URL_SCHEMES.iter().any(|scheme| starts_with(scheme))
        && Url::parse(text).is_ok_and(|url| url.host_str().is_some_and(|host| !host.is_empty()))
}

/// The phone rule: only the digits `0` to `9`, spaces, `+`, `-`, `(` and `)`, with 6 to 20 digits.
pub(crate) fn valid_phone(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '+' | '-' | '(' | ')'))
        && PHONE_DIGITS.contains(&text.chars().filter(char::is_ascii_digit).count())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(object) => object,
            other => panic!("not an object: {other}"),
        }
    }

    fn parsed(value: Value) -> LinkInput {
        parse_link(&object(value), true)
    }

    #[test]
    fn a_url_is_a_fragment_or_http_or_https_with_a_host() {
        for valid in [
            "#intro",
            "https://example.com",
            "http://example.com/a?b=c#d",
            "HTTPS://Example.COM/Path",
            "hTtP://127.0.0.1:8080/",
            "https://[::1]/",
            "https://bücher.example/ä",
            "https://user:pass@example.com",
            // The WHATWG parser skips the extra slashes after a special scheme: the host is `path`.
            "https:///path",
        ] {
            assert!(valid_url(valid), "{valid}");
        }
        for invalid in [
            "#",
            "#bad anchor",
            "?query",
            "/rss.xml",
            "ftp://example.com",
            "javascript:alert(1)",
            "example.com",
            "https://",
            "https://:8080/",
            "https://?q",
            "https://exa mple.com",
            "https://example.com/\u{A0}",
            "https://example.com/\tx",
            "https://example.com/\u{7}",
            "https://example.com/\u{85}",
            "https:example.com",
            "mailto:hi@example.com",
            "//example.com",
            "",
        ] {
            assert!(!valid_url(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn a_valid_url_has_at_most_2048_characters() {
        let url = |length: usize| format!("https://example.com/{}", "é".repeat(length - 20));

        assert_eq!(url(MAX_URL_CHARS).chars().count(), MAX_URL_CHARS);
        assert!(valid_url(&url(MAX_URL_CHARS)));
        assert!(!valid_url(&url(MAX_URL_CHARS + 1)));
    }

    #[test]
    fn a_valid_phone_number_has_6_to_20_digits_and_only_its_signs() {
        for valid in [
            "123456",
            "+31 20 123 4567",
            "(020) 123-4567",
            "12345678901234567890",
            "  1 2 3 4 5 6  ",
        ] {
            assert!(valid_phone(valid), "{valid}");
        }
        for invalid in [
            "12345",
            "123456789012345678901",
            "12ab",
            "+31.20.123.4567",
            "+31\t20 123 4567",
            "١٢٣٤٥٦",
            "",
        ] {
            assert!(!valid_phone(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn a_link_object_keeps_only_the_members_of_its_type() {
        assert_eq!(
            parsed(json!({ "type": "url", "url": " https://a.example ", "leaf": 5, "email": [] })),
            LinkInput::Complete(Link::Url {
                url: "https://a.example".to_owned(),
                new_tab: false,
                text: None
            })
        );
        assert_eq!(
            parsed(
                json!({ "type": "page", "leaf": "9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10", "text": "", "new_tab": true, "suffix": " ?view=all#intro " })
            ),
            LinkInput::Complete(Link::Page {
                leaf: "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10"
                    .parse()
                    .expect("a UUID"),
                new_tab: true,
                suffix: Some("?view=all#intro".to_owned()),
                text: None
            })
        );
        assert_eq!(
            parsed(json!({ "type": "phone", "phone": "123456", "text": "Call" })),
            LinkInput::Complete(Link::Phone {
                phone: "123456".to_owned(),
                text: Some("Call".to_owned())
            })
        );
    }

    #[test]
    fn a_link_without_a_target_is_incomplete() {
        for (value, link_type) in [
            (json!({ "type": "page" }), LinkType::Page),
            (json!({ "type": "page", "leaf": null }), LinkType::Page),
            (json!({ "type": "page", "leaf": "" }), LinkType::Page),
            (json!({ "type": "asset", "asset": null }), LinkType::Asset),
            (json!({ "type": "url", "url": " \t\n" }), LinkType::Url),
            (json!({ "type": "email", "email": null }), LinkType::Email),
            (json!({ "type": "phone", "phone": "" }), LinkType::Phone),
        ] {
            assert_eq!(
                parsed(value.clone()),
                LinkInput::Incomplete(link_type),
                "{value}"
            );
        }
    }

    #[test]
    fn a_member_of_the_wrong_json_type_is_not_a_link() {
        for value in [
            json!({}),
            json!({ "type": "fax", "fax": "123456" }),
            json!({ "type": 1 }),
            json!({ "type": "URL", "url": "https://a.example" }),
            json!({ "type": "url", "url": 5 }),
            json!({ "type": "url", "url": "https://a.example", "new_tab": null }),
            json!({ "type": "url", "url": "https://a.example", "new_tab": "yes" }),
            json!({ "type": "url", "url": "https://a.example", "text": 5 }),
            json!({ "type": "page", "leaf": "person-1" }),
            json!({ "type": "page", "leaf": 7 }),
            json!({ "type": "page", "new_tab": "x" }),
            json!({ "type": "page", "suffix": 7 }),
            json!({ "type": "asset", "new_tab": null }),
            json!({ "type": "asset", "asset": "file.pdf" }),
            json!({ "type": "email", "email": ["hi@example.com"] }),
            // The wrong type of a member counts even when the target is missing.
            json!({ "type": "phone", "text": false }),
        ] {
            assert_eq!(parsed(value.clone()), LinkInput::Malformed, "{value}");
        }
    }

    #[test]
    fn a_link_mark_has_no_text_member() {
        let mark = |value: Value| parse_link(&object(value), false);

        assert_eq!(
            mark(json!({ "type": "email", "email": "hi@example.com", "text": 5 })),
            LinkInput::Complete(Link::Email {
                email: "hi@example.com".to_owned(),
                text: None
            })
        );
        assert_eq!(
            mark(json!({ "type": "url", "url": "https://a.example", "text": "x" })),
            LinkInput::Complete(Link::Url {
                url: "https://a.example".to_owned(),
                new_tab: false,
                text: None
            })
        );
    }

    #[test]
    fn the_target_rule_follows_the_link_type() {
        let url = |url: &str| Link::Url {
            url: url.to_owned(),
            new_tab: false,
            text: None,
        };
        assert_eq!(target_problem(&url("https://a.example")), None);
        assert_eq!(target_problem(&url("ftp://a.example")), Some(URL));
        assert_eq!(
            target_problem(&Link::Email {
                email: "not-an-email".to_owned(),
                text: None
            }),
            Some(EMAIL)
        );
        assert_eq!(
            target_problem(&Link::Phone {
                phone: "12ab".to_owned(),
                text: None
            }),
            Some(PHONE)
        );
        assert_eq!(
            target_problem(&Link::Page {
                leaf: LeafId::from_uuid(Uuid::from_u128(1)).expect("not nil"),
                new_tab: false,
                suffix: None,
                text: None
            }),
            None
        );
    }
}

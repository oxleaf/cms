//! The input rules of the reference field types (docs/spec/content-model.md 6.8 to 6.10):
//! relation, asset and link.
//!
//! Each normalizer returns the canonical stored value, the shape `read` returns (identifiers in
//! lowercase, a link with only the members of its type), or `None` when the input does not have
//! the field type's shape. It reports the save-tier problems of the value once each, in the order
//! its subsection lists the rules, and the string rule of 5.4 last (plan D8). `refs` is asked only
//! for the type of a target; a target it does not know is stored without a problem (5.4).
//!
//! The link object (`parse_link`), the URL rule (`valid_url`), the phone rule (`valid_phone`) and
//! the target rules (`target_problem`, `Check::non_routable`) are crate-private so that the link
//! marks of rich text (7.3, 7.5) use the same code: a link field and a link mark can never
//! disagree (plan D13).

use std::collections::HashSet;

use serde_json::{Map, Value};
use url::Url;
use uuid::Uuid;

use super::apply::{Check, has_control_character};
use super::read;
use crate::id::{AssetId, LeafId};
use crate::schema::description::{AssetKind, LinkType};
use crate::schema::messages::{
    ASSET_TYPE, BLOCKS_MAX, CONTROL_CHARACTER, DUPLICATE, EMAIL, LINK_TYPE, MAX_CHOICES,
    MAX_LENGTH, PHONE, TARGET_TYPE, TYPE, URL,
};
use crate::schema::path::FieldPath;
use crate::schema::problem::{Problem, Tier};
use crate::schema::rich_text::URL_SCHEMES;
use crate::schema::values::{Email, Link};

/// The most characters (code points) a valid URL has (6.10).
pub(crate) const MAX_URL_CHARS: usize = 2_048;

/// The most characters (code points) the `text` of a link field has (6.10).
pub(crate) const MAX_LINK_TEXT_CHARS: u32 = 200;

/// The fewest and the most digits of a valid phone number (6.10).
const PHONE_DIGITS: std::ops::RangeInclusive<usize> = 6..=20;

impl Check<'_> {
    /// Relation (6.8): a UUID string in any letter case, stored in lowercase, or `null`; a
    /// multiple relation takes an array of them, `null` becoming `[]`. Rules, in this order: a
    /// string that is not a UUID (`validation.type`), the same leaf twice (`validation.duplicate`),
    /// more leaves than `max` (`validation.maxChoices` `{ max }`), a target that `refs` knows and
    /// whose content type is not in `to` (`validation.targetType`).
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

    /// Asset (6.9): as a relation. Rules, in this order: not a UUID (`validation.type`), the same
    /// asset twice (`validation.duplicate`), more assets than `max` (`blocks.max` `{ max }`), an
    /// asset that `refs` knows and whose kind is not in a non-empty `accept`
    /// (`validation.assetType`).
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

    /// Link (6.10): `null`, or a link object stored in its canonical form (rules 1 to 5): only
    /// the members of its type, `text` and for `url` `new_tab` always present, `""` as `null`,
    /// targets trimmed, and a link without a target stored as `null`. Rules, in this order, all
    /// at the field's path: not a link object (`validation.type`, and nothing else), a type
    /// outside `link_types` (`validation.linkType`), then for a complete link its target rule
    /// (`validation.url`, `validation.email` or `validation.phone`), a `text` longer than 200
    /// characters (`validation.maxLength` `{ max: 200 }`), a `page` link to a leaf that `refs`
    /// knows as non-routable (`validation.targetType`), and the string rule.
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
        // Rule 5: a link is complete or absent. The members of an incomplete link are dropped, so
        // no other rule looks at them.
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

    /// Whether `refs` knows the leaf and the description knows its content type as non-routable:
    /// a `page` link may not point at it (6.10, 7.5). A leaf of a content type the description
    /// does not know is not known as non-routable.
    pub(crate) fn non_routable(&self, leaf: LeafId) -> bool {
        self.refs
            .leaf(leaf)
            .and_then(|facts| self.description.content_type(&facts.content_type))
            .is_some_and(|def| !def.routable)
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

/// A link object read as input (6.10 rules 1 to 5).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum LinkInput {
    /// Not a link object: `type` is missing or not one of `page`, `url`, `email`, `phone`, or a
    /// member of that type has the wrong JSON type (`leaf` not a UUID string, `url`, `email`,
    /// `phone` or `text` not a string or `null`, `new_tab` not a boolean).
    Malformed,
    /// A link of this type whose target member is missing, `null` or `""` after trimming: it is
    /// stored as `null` (rule 5).
    Incomplete(LinkType),
    /// A complete link in its canonical form. Its target has not been checked by its rule yet
    /// (`target_problem`).
    Complete(Link),
}

/// Reads a link object (6.10 rules 1 to 5): only the members of its type are looked at, every
/// other member is dropped. `with_text` says whether `text` is one of its members: a link field
/// has it, a rich text link mark does not (7.3), and there `text` is dropped like any other
/// member. `text` `""` becomes `null`; `new_tab` missing means `false`; `leaf` follows the input
/// rule of a relation (any letter case, stored in lowercase); `url`, `email` and `phone` lose
/// their leading and trailing tabs, line breaks and spaces.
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
        (LinkType::Url, Some(Value::Bool(new_tab))) => *new_tab,
        (LinkType::Url, Some(_)) => return LinkInput::Malformed,
        _ => false,
    };

    let link = match link_type {
        LinkType::Page => match object.get("leaf") {
            None | Some(Value::Null) => None,
            Some(Value::String(leaf)) if leaf.is_empty() => None,
            Some(leaf) => match read::identifier(leaf).and_then(|id| LeafId::from_uuid(id).ok()) {
                Some(id) => Some(Link::Page { leaf: id, text }),
                None => return LinkInput::Malformed,
            },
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

/// The `url`, `email` or `phone` member of a link object: `Some(Some(target))` for a string,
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
        Link::Url { .. } => LinkType::Url,
        Link::Email { .. } => LinkType::Email,
        Link::Phone { .. } => LinkType::Phone,
    }
}

/// The strings a link carries besides its type: its `url`, `email` or `phone` (none for a
/// `page` link, whose leaf is an identifier) and its `text`.
fn strings(link: &Link) -> [Option<&str>; 2] {
    match link {
        Link::Page { text, .. } => [None, text.as_deref()],
        Link::Url { url, text, .. } => [Some(url), text.as_deref()],
        Link::Email { email, text } => [Some(email), text.as_deref()],
        Link::Phone { phone, text } => [Some(phone), text.as_deref()],
    }
}

/// The key of the rule of 6.10 that the link's target breaks, if any: `validation.url` for a
/// `url` that is not a valid URL, `validation.email` for an `email` that fails the rule of 6.6,
/// `validation.phone` for a `phone` that is not a valid phone number. A `page` link's target is
/// checked against `refs` (`Check::non_routable`).
pub(crate) fn target_problem(link: &Link) -> Option<&'static str> {
    match link {
        Link::Page { .. } => None,
        Link::Url { url, .. } => (!valid_url(url)).then_some(URL),
        Link::Email { email, .. } => Email::try_from(email.as_str()).is_err().then_some(EMAIL),
        Link::Phone { phone, .. } => (!valid_phone(phone)).then_some(PHONE),
    }
}

/// The URL rule of 6.10, on a URL that has already lost its leading and trailing blanks: at most
/// 2,048 characters, no whitespace or control character, `http://` or `https://` at the start
/// (ASCII letters in any case), and the WHATWG URL parser gives a URL with a non-empty host. The
/// URL is stored as entered, never as the parser serializes it.
///
/// The schemes are those of the catalogue's `url_schemes` (7.3), so the description tells the
/// admin exactly the list the server checks, for link fields and link marks alike.
pub(crate) fn valid_url(text: &str) -> bool {
    let starts_with = |scheme: &str| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            && text.get(scheme.len()..scheme.len() + 3) == Some("://")
    };
    text.chars().count() <= MAX_URL_CHARS
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
        && URL_SCHEMES.iter().any(|scheme| starts_with(scheme))
        && Url::parse(text).is_ok_and(|url| url.host_str().is_some_and(|host| !host.is_empty()))
}

/// The phone rule of 6.10: only the digits `0` to `9`, spaces, `+`, `-`, `(` and `)`, with 6 to
/// 20 digits.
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
    fn a_valid_url_is_http_or_https_with_a_host_and_nothing_else() {
        for valid in [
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
                json!({ "type": "page", "leaf": "9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10", "text": "", "new_tab": "x" })
            ),
            LinkInput::Complete(Link::Page {
                leaf: "9b2c7c1e-5a0d-4a53-8f0e-2f3f1c6f7a10"
                    .parse()
                    .expect("a UUID"),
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
                text: None
            }),
            None
        );
    }
}

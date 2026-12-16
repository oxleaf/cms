//! The JSON form of a time: an RFC 3339 string in UTC with the `Z` suffix, without a fraction for a
//! whole second and with exactly three fraction digits otherwise. Any RFC 3339 offset reads, as
//! UTC. An extension writes and reads times in this form with these helpers, as core does.

use std::borrow::Cow;

use laravel::time::Timestamp;

/// The JSON form of a time: `2026-12-01T12:00:00Z`, `2026-12-01T12:00:00.120Z`.
///
/// Jiff's own form drops trailing fraction zeros (`.12Z`), so the precision is set here.
pub fn wire(at: Timestamp) -> String {
    if at.subsec_nanosecond() == 0 {
        format!("{at:.0}")
    } else {
        format!("{at:.3}")
    }
}

/// `#[serde(serialize_with = "crate::time::serialize")]`: a time in its JSON form.
pub fn serialize<S: serde::Serializer>(at: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&wire(*at))
}

/// `#[serde(serialize_with = "crate::time::serialize_option")]`: an optional time in its JSON form
/// or `null`.
#[allow(
    clippy::ref_option,
    reason = "the signature serde's `serialize_with` attribute calls"
)]
pub fn serialize_option<S: serde::Serializer>(
    at: &Option<Timestamp>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match at {
        Some(at) => serialize(at, serializer),
        None => serializer.serialize_none(),
    }
}

/// `#[serde(default, deserialize_with = "crate::time::deserialize_option")]`: an optional time
/// read from its JSON form with [`parse`], or `null`.
///
/// # Errors
///
/// A value that is neither `null` nor such a time.
pub fn deserialize_option<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Timestamp>, D::Error> {
    use serde::Deserialize as _;
    use serde::de::Error as _;
    Option::<String>::deserialize(deserializer)?
        .map(|text| parse(&text).map_err(D::Error::custom))
        .transpose()
}

/// A time read from its JSON form, with any offset, as UTC.
///
/// # Errors
///
/// Returns the message of a value that is not such a time.
pub fn parse(text: &str) -> Result<Timestamp, String> {
    // Jiff's parser reads ISO 8601 and RFC 9557 as well (no seconds, an hour-only offset, a
    // space, a bracketed time zone, the basic format), so the shape is checked first.
    if !is_rfc_3339(text) {
        return Err(format!("not an RFC 3339 time: {text:?}"));
    }
    text.parse::<Timestamp>()
        .map_err(|_| format!("not an RFC 3339 time: {text:?}"))
}

/// Whether `text` has the shape of RFC 3339's `date-time` that the framework's `datetime`
/// validation rule accepts: `YYYY-MM-DD`, `T`, `HH:MM:SS` without a leap second, an optional
/// fraction of one to nine digits, then `Z` or `+HH:MM`/`-HH:MM`, with `T` and `Z` in either
/// case. The framework keeps that check private to its validator, so it is repeated here; jiff
/// checks the calendar date and the range of a `Timestamp`.
fn is_rfc_3339(text: &str) -> bool {
    let bytes = text.as_bytes();
    let is = |at: usize, allowed: &[u8]| bytes.get(at).is_some_and(|byte| allowed.contains(byte));
    let below = |at: usize, limit: u8| match (bytes.get(at), bytes.get(at + 1)) {
        (Some(tens @ b'0'..=b'9'), Some(ones @ b'0'..=b'9')) => {
            (tens - b'0') * 10 + (ones - b'0') < limit
        }
        _ => false,
    };

    let date_and_time = [0, 2, 5, 8].into_iter().all(|at| below(at, 100))
        && is(4, b"-")
        && is(7, b"-")
        && is(10, b"Tt")
        && below(11, 24)
        && is(13, b":")
        && below(14, 60)
        && is(16, b":")
        && below(17, 60);
    if !date_and_time {
        return false;
    }
    let mut at = 19;
    if is(at, b".") {
        let fraction = bytes[at + 1..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if !(1..=9).contains(&fraction) {
            return false;
        }
        at += 1 + fraction;
    }
    match bytes.get(at) {
        Some(b'Z' | b'z') => at + 1 == bytes.len(),
        Some(b'+' | b'-') => {
            at + 6 == bytes.len() && below(at + 1, 24) && is(at + 3, b":") && below(at + 4, 60)
        }
        _ => false,
    }
}

/// The JSON Schema of a time, `{"type": "string", "format": "date-time"}`, for
/// `#[schemars(with = "crate::time::WireTime")]`: schemars 1.2.3 has no schema for jiff 1.x.
pub struct WireTime;

impl schemars::JsonSchema for WireTime {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "DateTime".into()
    }

    fn schema_id() -> Cow<'static, str> {
        "oxleaf::time::WireTime".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "format": "date-time"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    #[test]
    fn a_time_has_no_fraction_or_exactly_three_digits() {
        assert_eq!(wire(at("2026-12-01T12:00:00Z")), "2026-12-01T12:00:00Z");
        assert_eq!(
            wire(at("2026-12-01T12:00:00.12Z")),
            "2026-12-01T12:00:00.120Z"
        );
        assert_eq!(
            wire(at("2026-12-01T12:00:00.123Z")),
            "2026-12-01T12:00:00.123Z"
        );
        assert_eq!(
            wire(at("0999-01-02T03:04:05.006Z")),
            "0999-01-02T03:04:05.006Z"
        );
    }

    #[test]
    fn any_offset_reads_as_utc() {
        assert_eq!(
            parse("2026-12-01T13:00:00+01:00"),
            Ok(at("2026-12-01T12:00:00Z"))
        );
        assert_eq!(
            parse("2026-12-01T12:00:00.5z"),
            Ok(at("2026-12-01T12:00:00.500Z"))
        );
        assert_eq!(
            parse("2026-12-01t12:00:00-23:59"),
            Ok(at("2026-12-02T11:59:00Z"))
        );
        assert_eq!(
            parse("2026-12-01T12:00:00.123456789Z"),
            Ok(at("2026-12-01T12:00:00.123456789Z"))
        );
        for text in ["", "yesterday", "2026-12-01", "2026-12-01T12:00:00"] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_time_outside_the_framework_rule_for_rfc_3339_is_refused() {
        for text in [
            "2026-12-01T12:00Z",
            "2026-12-01T12:00:00+01",
            "2026-12-01T12:00:00+0100",
            "2026-12-01T12:00:00+01:00[Europe/Amsterdam]",
            "2026-12-01T12:00:00Z[UTC]",
            "20261201T120000Z",
            "2026-12-01 12:00:00Z",
            "2026-12-01T12:00:00.Z",
            "2026-12-01T12:00:00+24:00",
            "2026-12-01T12:00:00+01:60",
            "2026-12-31T23:59:60Z",
            "2026-12-01T24:00:00Z",
            "2026-12-01T12:00:00.1234567891Z",
            "+002026-12-01T12:00:00Z",
            "2026-12-01T12:00:00Z ",
            "2026-13-01T12:00:00Z",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn the_schema_is_an_inline_date_time_string() {
        let schema =
            schemars::SchemaGenerator::default().into_root_schema_for::<Option<WireTime>>();
        assert_eq!(
            serde_json::to_value(&schema).expect("JSON")["type"],
            serde_json::json!(["string", "null"])
        );
        let schema = schemars::schema_for!(WireTime);
        let value = serde_json::to_value(&schema).expect("JSON");
        assert_eq!(value["type"], "string");
        assert_eq!(value["format"], "date-time");
    }
}

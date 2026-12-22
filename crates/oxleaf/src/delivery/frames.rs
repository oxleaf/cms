//! The `frame-src` of the site's pages: which origins a page may frame, so the player of an embed
//! field loads and an unknown frame does not.

use laravel::http::{HeaderMap, HeaderValue, Next, Request, Response, header, middleware};

use super::handler::is_site_fallback;
use crate::schema::embed::PLAYER_ORIGINS;
use crate::schema::{FieldType, SchemaDescription};

const FRAME_SRC: &str = "frame-src";

/// Where a policy without `frame-src` takes the allowed frames from, in order.
const FALLBACKS: [&str; 2] = ["child-src", "default-src"];

/// Whether a page of this schema can hold an embed: a content type, block or field group has an
/// embed field.
pub(super) fn can_embed(schema: &SchemaDescription) -> bool {
    let types = schema.content_types.iter().map(|def| &def.fields);
    let blocks = schema.blocks.iter().map(|def| &def.fields);
    let groups = schema.groups.iter().map(|def| &def.fields);
    types
        .chain(blocks)
        .chain(groups)
        .flatten()
        .any(|field| field.kind.field_type() == FieldType::Embed)
}

/// Lets every HTML answer of the site fallback frame the players of the embed providers. Every
/// page gets it, not only one with a video: a client-side visit keeps the policy of the document
/// it started from. It runs outside the app's own web middleware, so it adds to a policy set there.
#[middleware]
pub(super) async fn allow_players(request: Request, next: Next) -> Response {
    let page = is_site_fallback(&request);
    let mut response = next.run(request).await;
    let html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"));
    if page && html {
        allow_frames(response.headers_mut());
    }
    response
}

fn allow_frames(headers: &mut HeaderMap) {
    // Several policies can stand in several headers or in one, separated by commas. A value that
    // is no text stays as it is: a browser enforces it next to ours.
    let mut policies: Vec<String> = Vec::new();
    let mut opaque: Vec<HeaderValue> = Vec::new();
    for value in headers.get_all(header::CONTENT_SECURITY_POLICY) {
        match value.to_str() {
            Ok(text) => policies.extend(
                text.split(',')
                    .map(str::trim)
                    .filter(|policy| !policy.is_empty())
                    .map(str::to_owned),
            ),
            Err(_) => opaque.push(value.clone()),
        }
    }
    headers.remove(header::CONTENT_SECURITY_POLICY);
    let values = with_players(&policies)
        .into_iter()
        .filter_map(|policy| HeaderValue::from_str(&policy).ok())
        .chain(opaque);
    for value in values {
        headers.append(header::CONTENT_SECURITY_POLICY, value);
    }
}

/// The policies with the players allowed. A browser enforces every policy, so each one that
/// limits frames gets the origins: in its `frame-src`, or in a new one that starts from the
/// directive it falls back to. When none limits frames, the first one gets a `frame-src` of the
/// site itself and the players.
fn with_players(policies: &[String]) -> Vec<String> {
    let mut limited = false;
    let mut out: Vec<String> = policies
        .iter()
        .map(|policy| {
            let mut directives: Vec<String> = policy
                .split(';')
                .map(str::trim)
                .filter(|directive| !directive.is_empty())
                .map(str::to_owned)
                .collect();
            // A browser reads the first directive of a name and ignores the others.
            let position = |name: &str| {
                directives.iter().position(|directive| {
                    directive
                        .split_ascii_whitespace()
                        .next()
                        .is_some_and(|found| found.eq_ignore_ascii_case(name))
                })
            };
            if let Some(index) = position(FRAME_SRC) {
                limited = true;
                directives[index] = frame_src(&directives[index]);
            } else if let Some(index) = FALLBACKS.into_iter().find_map(position) {
                limited = true;
                directives.push(frame_src(&directives[index]));
            }
            directives.join("; ")
        })
        .collect();
    if !limited {
        let directive = frame_src("frame-src 'self'");
        match out.first_mut() {
            Some(first) => *first = format!("{first}; {directive}"),
            None => out.push(directive),
        }
    }
    out
}

/// A `frame-src` with the sources of `directive`, without `'none'`, and the players' origins.
fn frame_src(directive: &str) -> String {
    let mut sources: Vec<&str> = directive
        .split_ascii_whitespace()
        .skip(1)
        .filter(|source| !source.eq_ignore_ascii_case("'none'"))
        .collect();
    for origin in PLAYER_ORIGINS {
        if !sources
            .iter()
            .any(|source| source.eq_ignore_ascii_case(origin))
        {
            sources.push(origin);
        }
    }
    format!("{FRAME_SRC} {}", sources.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYERS: &str = "https://www.youtube-nocookie.com https://player.vimeo.com";

    #[test]
    fn every_policy_that_limits_frames_allows_the_players() {
        let cases: [(&[&str], &[&str]); 9] = [
            (&[], &["frame-src 'self' {players}"]),
            (&["img-src *"], &["img-src *; frame-src 'self' {players}"]),
            (
                &["frame-ancestors 'self' https://admin.test"],
                &["frame-ancestors 'self' https://admin.test; frame-src 'self' {players}"],
            ),
            (
                &["default-src 'self'; Frame-Src https://maps.test"],
                &["default-src 'self'; frame-src https://maps.test {players}"],
            ),
            (&["frame-src 'none'"], &["frame-src {players}"]),
            (
                &["default-src 'none'; img-src *"],
                &["default-src 'none'; img-src *; frame-src {players}"],
            ),
            (
                &["default-src 'none'; child-src 'self'"],
                &["default-src 'none'; child-src 'self'; frame-src 'self' {players}"],
            ),
            (
                &["frame-src https://player.vimeo.com https://www.youtube-nocookie.com"],
                &["frame-src https://player.vimeo.com https://www.youtube-nocookie.com"],
            ),
            (
                &["img-src *", "default-src 'self'", "frame-src 'self'"],
                &[
                    "img-src *",
                    "default-src 'self'; frame-src 'self' {players}",
                    "frame-src 'self' {players}",
                ],
            ),
        ];
        for (policies, expected) in cases {
            let policies: Vec<String> = policies.iter().map(|p| (*p).to_owned()).collect();
            let expected: Vec<String> = expected
                .iter()
                .map(|policy| policy.replace("{players}", PLAYERS))
                .collect();
            assert_eq!(with_players(&policies), expected, "{policies:?}");
        }
    }

    #[test]
    fn policies_that_share_a_header_are_read_apart() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'self', frame-src 'none'"),
        );

        allow_frames(&mut headers);

        let policies: Vec<&str> = headers
            .get_all(header::CONTENT_SECURITY_POLICY)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect();
        assert_eq!(
            policies,
            [
                format!("default-src 'self'; frame-src 'self' {PLAYERS}"),
                format!("frame-src {PLAYERS}"),
            ]
        );
    }
}

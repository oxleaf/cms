//! Preview tokens: a self-contained, signed grant to see one leaf's working draft on one site for
//! an hour.
//!
//! ```text
//! token     = "v1." payload "." signature
//! payload   = base64url (no padding) of {"l":"<leaf id>","s":"<site handle>","e":<expiry, Unix seconds>}
//! signature = base64url (no padding) of HMAC-SHA256(key, "v1." payload)
//! key       = HMAC-SHA256(the raw APP_KEY string, "oxleaf:preview-token:v1")
//! ```
//!
//! Nothing is stored for a token. It is bound to a leaf and a site, not to a user, a session or a
//! version of the draft. The key material is the raw `APP_KEY` string as the framework's
//! configuration holds it, a `base64:` prefix included; a token signed under a key of
//! `APP_PREVIOUS_KEYS` still verifies, so rotating the key does not end an open preview at once.
//!
//! Oxleaf signs its own token instead of using the framework's signed URLs: the site handler is a
//! fallback route, which has no URL of its own to sign, and the framework's signature covers the
//! scheme and host, where a preview is bound to a leaf and a site.

use std::sync::Arc;

use base64ct::{Base64UrlUnpadded, Encoding as _};
use hmac::{Hmac, KeyInit, Mac};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::clock::Clock;
use crate::id::LeafId;

/// How long a preview token is valid, in seconds.
pub const PREVIEW_TOKEN_TTL_SECONDS: i64 = 3600;

/// The first part of every token.
const VERSION: &str = "v1";

/// What the signing key is derived for.
const CONTEXT: &[u8] = b"oxleaf:preview-token:v1";

/// The length of an HMAC-SHA256 tag.
const TAG_LEN: usize = 32;

/// What a valid token grants: the working draft of `leaf` on `site` until `expires_at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewClaims {
    /// The leaf whose working draft the token shows.
    pub leaf: LeafId,
    /// The handle of the site.
    pub site: String,
    /// When the token stops being valid.
    pub expires_at: Timestamp,
}

/// Why a token is not valid, in the order the checks run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewTokenError {
    /// Not three parts separated by `.`, a first part other than `v1`, a part that is not
    /// base64url without padding, or a payload that is not exactly the token's JSON object.
    Malformed,
    /// The signature is not the HMAC of the first two parts under the key derived from `APP_KEY`
    /// nor under one derived from a key of `APP_PREVIOUS_KEYS`.
    BadSignature,
    /// The token is for another site.
    WrongSite,
    /// The app clock's now is at or after the token's expiry.
    Expired,
}

impl std::fmt::Display for PreviewTokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PreviewTokenError::Malformed => "the preview token is malformed",
            PreviewTokenError::BadSignature => "the preview token's signature is not valid",
            PreviewTokenError::WrongSite => "the preview token is for another site",
            PreviewTokenError::Expired => "the preview token has expired",
        })
    }
}

impl std::error::Error for PreviewTokenError {}

/// The payload of a token, with its members in their order.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    l: String,
    s: String,
    e: i64,
}

/// Issues and verifies preview tokens with the app's keys and clock. A container service:
/// `Inject<PreviewTokens>`, or `TestApp::resolve`.
pub struct PreviewTokens {
    /// The key derived from `APP_KEY`; `None` when `APP_KEY` is unset or empty.
    current: Option<[u8; TAG_LEN]>,
    /// The keys derived from `APP_PREVIOUS_KEYS`, in order, empty entries left out.
    previous: Vec<[u8; TAG_LEN]>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for PreviewTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewTokens")
            .field("current", &self.current.is_some())
            .field("previous", &self.previous.len())
            .finish_non_exhaustive()
    }
}

#[laravel::container::singleton]
async fn preview_tokens(
    app: laravel::config::Section<laravel::config::app::App>,
    clock: Arc<dyn Clock>,
) -> laravel::Result<PreviewTokens> {
    Ok(PreviewTokens::new(
        app.key.as_deref(),
        &app.previous_keys,
        clock,
    ))
}

impl PreviewTokens {
    /// The tokens of an app with this `APP_KEY`, these `APP_PREVIOUS_KEYS` and this clock.
    pub(crate) fn new(key: Option<&str>, previous: &[String], clock: Arc<dyn Clock>) -> Self {
        PreviewTokens {
            current: key.filter(|key| !key.is_empty()).map(derive),
            previous: previous
                .iter()
                .map(String::as_str)
                .filter(|key| !key.is_empty())
                .map(derive)
                .collect(),
            clock,
        }
    }

    /// Whether the app has an `APP_KEY` to sign with. Without one, [`issue`](Self::issue) gives a
    /// token that never verifies.
    pub(crate) fn can_issue(&self) -> bool {
        self.current.is_some()
    }

    /// A token for this leaf and site that expires [`PREVIEW_TOKEN_TTL_SECONDS`] after the app
    /// clock's now (in whole seconds), with that expiry. It is signed with `APP_KEY`; an app
    /// without one gets a token that no app verifies.
    #[must_use]
    pub fn issue(&self, leaf: LeafId, site: &str) -> (String, Timestamp) {
        let expiry = self
            .clock
            .now()
            .as_second()
            .saturating_add(PREVIEW_TOKEN_TTL_SECONDS);
        let expires_at = Timestamp::from_second(expiry).unwrap_or(Timestamp::MAX);
        let payload = Payload {
            l: leaf.to_string(),
            s: site.to_owned(),
            e: expires_at.as_second(),
        };
        let json = serde_json::to_vec(&payload)
            .unwrap_or_else(|_| unreachable!("the payload of a token always serializes"));
        let signed = format!("{VERSION}.{}", Base64UrlUnpadded::encode_string(&json));
        // Without APP_KEY the token is signed with a key that verify never tries.
        let key = self.current.unwrap_or([0; TAG_LEN]);
        let tag = mac(&key, &signed).finalize().into_bytes();
        let token = format!("{signed}.{}", Base64UrlUnpadded::encode_string(&tag));
        (token, expires_at)
    }

    /// The claims of a token for the site `site`.
    ///
    /// # Errors
    ///
    /// The first [`PreviewTokenError`] that applies, checked in its order: `Malformed`,
    /// `BadSignature` (each key compared in constant time), `WrongSite`, `Expired`.
    pub fn verify(&self, token: &str, site: &str) -> Result<PreviewClaims, PreviewTokenError> {
        let mut parts = token.split('.');
        let (Some(version), Some(payload), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(PreviewTokenError::Malformed);
        };
        if version != VERSION {
            return Err(PreviewTokenError::Malformed);
        }
        let json =
            Base64UrlUnpadded::decode_vec(payload).map_err(|_| PreviewTokenError::Malformed)?;
        let tag =
            Base64UrlUnpadded::decode_vec(signature).map_err(|_| PreviewTokenError::Malformed)?;
        let decoded: Payload =
            serde_json::from_slice(&json).map_err(|_| PreviewTokenError::Malformed)?;
        let canonical = serde_json::to_vec(&decoded).map_err(|_| PreviewTokenError::Malformed)?;
        if canonical != json {
            return Err(PreviewTokenError::Malformed);
        }
        let leaf: LeafId = decoded
            .l
            .parse()
            .map_err(|_| PreviewTokenError::Malformed)?;
        if leaf.to_string() != decoded.l {
            return Err(PreviewTokenError::Malformed);
        }
        let expires_at =
            Timestamp::from_second(decoded.e).map_err(|_| PreviewTokenError::Malformed)?;

        let signed = &token[..version.len() + 1 + payload.len()];
        let mut valid = false;
        for key in self.current.iter().chain(&self.previous) {
            // Every key is tried, so the time taken does not tell which one matched.
            valid |= mac(key, signed).verify_slice(&tag).is_ok();
        }
        if !valid {
            return Err(PreviewTokenError::BadSignature);
        }
        if decoded.s != site {
            return Err(PreviewTokenError::WrongSite);
        }
        if self.clock.now() >= expires_at {
            return Err(PreviewTokenError::Expired);
        }
        Ok(PreviewClaims {
            leaf,
            site: decoded.s,
            expires_at,
        })
    }
}

/// The signing key derived from a raw `APP_KEY` string.
fn derive(app_key: &str) -> [u8; TAG_LEN] {
    let mut mac = new_mac(app_key.as_bytes());
    mac.update(CONTEXT);
    mac.finalize().into_bytes().into()
}

fn mac(key: &[u8; TAG_LEN], signed: &str) -> Hmac<Sha256> {
    let mut mac = new_mac(key);
    mac.update(signed.as_bytes());
    mac
}

fn new_mac(key: &[u8]) -> Hmac<Sha256> {
    <Hmac<Sha256> as KeyInit>::new_from_slice(key)
        .unwrap_or_else(|_| unreachable!("HMAC accepts every key length"))
}

/// The owner page of a leaf on a site: its nearest routable ancestor when the leaf itself is not
/// routable. An owned child leaf (a non-routable leaf in the page tree) always has one, because
/// every ancestor of a routable leaf is routable and the page tree starts at the home leaf; a leaf
/// under `/_data` never has one. A child previews as its owner page (delivery.md 13.2 and 13.3).
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn owner_page(
    storage: &dyn crate::storage::StorageRead,
    schema: &crate::schema::SchemaDescription,
    leaf: LeafId,
    site: &str,
) -> Result<Option<crate::storage::LeafSummary>, crate::storage::StorageError> {
    let ancestors = storage.ancestors(leaf, site).await?;
    Ok(ancestors.into_iter().rev().find(|ancestor| {
        schema
            .content_type(&ancestor.content_type)
            .is_some_and(|def| def.routable)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Timestamp);

    impl Clock for Fixed {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    fn at(second: i64) -> Arc<dyn Clock> {
        Arc::new(Fixed(Timestamp::from_second(second).expect("a time")))
    }

    fn leaf() -> LeafId {
        "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("a leaf id")
    }

    #[test]
    fn a_token_has_the_three_parts_and_the_canonical_payload() {
        let tokens = PreviewTokens::new(Some("base64:a2V5"), &[], at(1_000));
        let (token, expires_at) = tokens.issue(leaf(), "demo-en");

        assert_eq!(expires_at.as_second(), 4_600);
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "v1");
        assert_eq!(parts[2].len(), 43);
        let payload = Base64UrlUnpadded::decode_vec(parts[1]).expect("base64url");
        assert_eq!(
            String::from_utf8(payload).expect("UTF-8"),
            r#"{"l":"00000000-0000-4000-8000-000000000001","s":"demo-en","e":4600}"#
        );
        let claims = tokens.verify(&token, "demo-en").expect("valid");
        assert_eq!(claims.leaf, leaf());
        assert_eq!(claims.site, "demo-en");
    }

    #[test]
    fn the_key_is_derived_from_the_raw_app_key_string() {
        // HMAC-SHA256(key = "base64:a2V5", message = "oxleaf:preview-token:v1"), computed apart.
        let mut reference = new_mac(b"base64:a2V5");
        reference.update(b"oxleaf:preview-token:v1");
        let expected: [u8; 32] = reference.finalize().into_bytes().into();
        assert_eq!(derive("base64:a2V5"), expected);
        assert_ne!(derive("base64:a2V5"), derive("a2V5"));
    }

    #[test]
    fn a_payload_that_is_not_exactly_the_object_is_malformed() {
        let tokens = PreviewTokens::new(Some("k"), &[], at(1_000));
        let key = derive("k");
        let sign = |json: &str| {
            let signed = format!("v1.{}", Base64UrlUnpadded::encode_string(json.as_bytes()));
            let tag = mac(&key, &signed).finalize().into_bytes();
            format!("{signed}.{}", Base64UrlUnpadded::encode_string(&tag))
        };
        let id = "0000000a-0000-4000-8000-00000000000b";
        assert!(
            tokens
                .verify(&sign(&format!(r#"{{"l":"{id}","s":"a","e":2000}}"#)), "a")
                .is_ok()
        );
        for json in [
            format!(r#"{{"s":"a","l":"{id}","e":2000}}"#),
            format!(r#"{{"l":"{id}", "s":"a","e":2000}}"#),
            format!(r#"{{"l":"{id}","s":"a","e":2000,"x":1}}"#),
            format!(r#"{{"l":"{id}","s":"a"}}"#),
            r#"{"l":"nope","s":"a","e":2000}"#.to_owned(),
            format!(r#"{{"l":"{}","s":"a","e":2000}}"#, id.to_uppercase()),
            format!(r#"{{"l":"{id}","s":"a","e":"2000"}}"#),
            "[]".to_owned(),
        ] {
            assert_eq!(
                tokens.verify(&sign(&json), "a"),
                Err(PreviewTokenError::Malformed),
                "{json}"
            );
        }
    }

    #[test]
    fn the_checks_run_in_their_order() {
        let tokens = PreviewTokens::new(Some("k"), &[], at(1_000));
        let other = PreviewTokens::new(Some("other"), &[], at(1_000));
        let (token, _) = tokens.issue(leaf(), "demo-en");

        for malformed in [
            "",
            "x",
            "v1.e30",
            "v2.e30.AAAA",
            "v1.e30.AA.AA",
            "v1.!!.AAAA",
        ] {
            assert_eq!(
                tokens.verify(malformed, "demo-en"),
                Err(PreviewTokenError::Malformed),
                "{malformed:?}"
            );
        }
        // A bad signature wins over the wrong site and the expiry.
        let late = PreviewTokens::new(Some("other"), &[], at(9_999));
        assert_eq!(
            late.verify(&token, "demo-nl"),
            Err(PreviewTokenError::BadSignature)
        );
        assert_eq!(
            other.verify(&token, "demo-en"),
            Err(PreviewTokenError::BadSignature)
        );
        // The wrong site wins over the expiry.
        let expired = PreviewTokens::new(Some("k"), &[], at(4_600));
        assert_eq!(
            expired.verify(&token, "demo-nl"),
            Err(PreviewTokenError::WrongSite)
        );
        assert_eq!(
            expired.verify(&token, "demo-en"),
            Err(PreviewTokenError::Expired)
        );
        let just_before = PreviewTokens::new(Some("k"), &[], at(4_599));
        assert!(just_before.verify(&token, "demo-en").is_ok());
    }

    #[test]
    fn previous_keys_verify_and_only_app_key_signs() {
        let old = PreviewTokens::new(Some("k1"), &[], at(1_000));
        let (token, _) = old.issue(leaf(), "demo-en");

        let rotated = PreviewTokens::new(Some("k2"), &[String::new(), "k1".to_owned()], at(1_000));
        assert!(rotated.verify(&token, "demo-en").is_ok());
        let (new_token, _) = rotated.issue(leaf(), "demo-en");
        assert_eq!(
            old.verify(&new_token, "demo-en"),
            Err(PreviewTokenError::BadSignature)
        );
    }

    #[test]
    fn without_app_key_no_token_verifies() {
        let keyless = PreviewTokens::new(None, &[], at(1_000));
        assert!(!keyless.can_issue());
        let (token, _) = keyless.issue(leaf(), "demo-en");
        assert_eq!(
            keyless.verify(&token, "demo-en"),
            Err(PreviewTokenError::BadSignature)
        );
        let empty = PreviewTokens::new(Some(""), &[String::new()], at(1_000));
        assert!(!empty.can_issue());
        assert_eq!(
            empty.verify(&token, "demo-en"),
            Err(PreviewTokenError::BadSignature)
        );
    }
}

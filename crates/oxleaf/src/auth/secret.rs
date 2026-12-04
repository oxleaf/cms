//! The secrets of sessions, invitations and password resets (docs/spec/editorial-access.md 11.1):
//! 32 random bytes, handed out as 43 characters of unpadded base64url, and stored only as the
//! lowercase hex SHA-256 of that string.

use std::fmt;

use base64ct::{Base64UrlUnpadded, Encoding as _};
use sha2::{Digest as _, Sha256};

use crate::action::{Error, ErrorData, ErrorKind};

/// The random bytes of a secret.
const BYTES: usize = 32;
/// The characters of a secret as it is handed out.
pub(crate) const LENGTH: usize = 43;

/// A new secret: the text handed out once (`token`), and what is stored (`hash`). Its `Debug`
/// form shows neither.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret {
    /// 43 characters of unpadded base64url.
    pub(crate) token: String,
    /// The lowercase hex SHA-256 of `token`.
    pub(crate) hash: String,
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Secret {
    /// A secret of 32 new random bytes.
    ///
    /// # Errors
    ///
    /// `Internal` when the system has no random bytes.
    pub(crate) fn generate() -> Result<Secret, Error> {
        let mut bytes = [0_u8; BYTES];
        getrandom::fill(&mut bytes).map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                format!("no random bytes for a secret: {error}"),
                ErrorData::None,
            )
        })?;
        Ok(Secret::from_token(encode(&bytes)))
    }

    /// The secret of a token that is already known (a fixture's fixed token).
    pub(crate) fn from_token(token: String) -> Secret {
        let hash = hash(&token);
        Secret { token, hash }
    }
}

/// Unpadded base64url of some bytes: 43 characters for 32 bytes.
pub(crate) fn encode(bytes: &[u8]) -> String {
    Base64UrlUnpadded::encode_string(bytes)
}

/// The stored form of a secret: the lowercase hex SHA-256 of its text.
pub(crate) fn hash(token: &str) -> String {
    use fmt::Write as _;

    Sha256::digest(token.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// Whether a text has the form of a secret: 43 characters of the base64url alphabet.
pub(crate) fn is_well_formed(token: &str) -> bool {
    token.len() == LENGTH
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_43_base64url_characters_stored_as_its_hex_sha_256() {
        let secret = Secret::generate().expect("random bytes");

        assert_eq!(secret.token.len(), 43);
        assert!(is_well_formed(&secret.token), "{}", secret.token);
        assert_eq!(secret.hash.len(), 64);
        assert!(
            secret
                .hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert_eq!(secret.hash, hash(&secret.token));
        assert_ne!(Secret::generate().expect("random bytes"), secret);
        assert_eq!(format!("{secret:?}"), "Secret(..)");
    }

    #[test]
    fn the_hash_is_the_sha_256_of_the_text() {
        // SHA-256 of the empty string and of "abc" (FIPS 180-2).
        assert_eq!(
            hash(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(encode(&[0xfb, 0xff]), "-_8");
        assert_eq!(encode(&[0; 32]).len(), 43);
    }

    #[test]
    fn only_43_characters_of_base64url_have_the_form_of_a_secret() {
        assert!(is_well_formed(
            "fixtureInvitationTokenFixtureInvitationToke"
        ));
        assert!(!is_well_formed("not-an-invitation-token"));
        assert!(!is_well_formed(
            "fixtureInvitationTokenFixtureInvitationTok="
        ));
        assert!(!is_well_formed(
            "fixtureInvitationTokenFixtureInvitationTokeX"
        ));
    }
}

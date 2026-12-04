//! Admin passwords (docs/spec/editorial-access.md 11.5): the length rule and the Argon2id hash.
//!
//! A password has 12 to 128 characters (Unicode scalar values), is never trimmed, and has no rule
//! about character classes. It is stored as an Argon2id PHC string
//! (`$argon2id$v=19$m=19456,t=2,p=1$<salt>$<hash>`), computed with the `argon2` crate: the
//! framework's hasher is bcrypt with a 72-byte cap ("Framework assumptions to verify" #5,
//! fallback). A password or a hash never appears in an output, a log or an error.

use std::sync::OnceLock;

use argon2::{
    Algorithm, Argon2, Params, PasswordHash, PasswordHasher as _, PasswordVerifier as _, Version,
};

use crate::action::{Error, ErrorData, ErrorKind};
use crate::schema::{FieldPath, Problem, Tier};

/// The fewest characters a password has.
pub(crate) const MIN_LENGTH: u32 = 12;
/// The most characters a password has.
pub(crate) const MAX_LENGTH: u32 = 128;

/// The message key of a password shorter than [`MIN_LENGTH`]; args `min`.
pub(crate) const TOO_SHORT: &str = "auth.passwordTooShort";
/// The message key of a password longer than [`MAX_LENGTH`]; args `max`.
pub(crate) const TOO_LONG: &str = "auth.passwordTooLong";

/// Argon2id with 19 MiB of memory, 2 iterations and parallelism 1 (the fallback of #5).
const MEMORY_KIB: u32 = 19 * 1024;
const ITERATIONS: u32 = 2;
const PARALLELISM: u32 = 1;
/// The bytes of a salt: the recommended 16.
const SALT_BYTES: usize = 16;

/// The problem of a password that breaks the length rule, on the path the operation names
/// (`password`, `new_password`); `None` for a password of 12 to 128 characters.
pub(crate) fn problem(password: &str, path: &str) -> Option<Problem> {
    let length = password.chars().count();
    if length < MIN_LENGTH as usize {
        Some(Problem::new(FieldPath::from(path), TOO_SHORT, Tier::Save).with("min", MIN_LENGTH))
    } else if length > MAX_LENGTH as usize {
        Some(Problem::new(FieldPath::from(path), TOO_LONG, Tier::Save).with("max", MAX_LENGTH))
    } else {
        None
    }
}

/// The length rule as an error: `ValidationFailed` with the one problem of [`problem`].
///
/// # Errors
///
/// `ValidationFailed` for a password shorter than 12 or longer than 128 characters.
pub(crate) fn check(password: &str, path: &str) -> Result<(), Error> {
    match problem(password, path) {
        None => Ok(()),
        Some(problem) => Err(Error::new(
            ErrorKind::ValidationFailed,
            "The password breaks the length rule.",
            ErrorData::ValidationFailed {
                problems: vec![problem],
            },
        )),
    }
}

fn hasher() -> Argon2<'static> {
    let params = Params::new(MEMORY_KIB, ITERATIONS, PARALLELISM, None)
        .expect("the Argon2id parameters of editorial-access.md 11.5 are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// The Argon2id PHC string of a password, with a new random salt.
///
/// # Errors
///
/// `Internal` when the system has no random bytes or the hash cannot be computed; the message
/// names neither the password nor the hash.
pub(crate) fn hash(password: &str) -> Result<String, Error> {
    let mut salt = [0_u8; SALT_BYTES];
    getrandom::fill(&mut salt).map_err(|error| internal(&format!("no random salt: {error}")))?;
    hasher()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| internal(&format!("the password could not be hashed: {error}")))
}

/// Whether a password matches a stored PHC string. A string that is not a PHC string matches
/// nothing.
pub(crate) fn verify(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        hasher()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// Verifies a password against a hash no user has, and answers false: what sign-in does for an
/// email without a user, so that its timing does not tell which emails exist (11.4 rule 3).
pub(crate) fn verify_nobody(password: &str) -> bool {
    static NOBODY: OnceLock<String> = OnceLock::new();
    let hash = NOBODY.get_or_init(|| {
        // A hash of random bytes nobody knows; without random bytes, of a fixed text that is not
        // a valid password (it has 129 characters), so it still matches no accepted password.
        let mut secret = [0_u8; 32];
        let text = match getrandom::fill(&mut secret) {
            Ok(()) => crate::auth::secret::encode(&secret),
            Err(_) => "x".repeat(MAX_LENGTH as usize + 1),
        };
        hash(&text).unwrap_or_default()
    });
    let _ = verify(password, hash);
    false
}

fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_has_12_to_128_characters_and_is_not_trimmed() {
        assert_eq!(problem("abcdefghijkl", "password"), None);
        assert_eq!(problem(&"é".repeat(128), "password"), None);

        let short = problem("short", "password").expect("too short");
        assert_eq!(
            (short.path.as_str(), short.key.as_str()),
            ("password", "auth.passwordTooShort")
        );
        assert_eq!(short.args["min"], 12);
        assert_eq!(short.tier, Tier::Save);
        // Spaces count: eleven characters with a space around them are thirteen.
        assert_eq!(problem(" abcdefghijk ", "password"), None);
        assert!(problem("   abcdefgh", "new_password").is_some());

        let long = problem(&"a".repeat(129), "new_password").expect("too long");
        assert_eq!(
            (long.path.as_str(), long.key.as_str()),
            ("new_password", "auth.passwordTooLong")
        );
        assert_eq!(long.args["max"], 128);

        let error = check("short", "password").expect_err("too short");
        assert_eq!(error.kind, ErrorKind::ValidationFailed);
        assert!(!error.message.contains("short"), "{}", error.message);
    }

    #[test]
    fn a_hash_is_an_argon2id_phc_string_that_verifies_only_its_password() {
        let first = hash("oxleaf-fixture-password-1").expect("a hash");
        let second = hash("oxleaf-fixture-password-1").expect("a hash");

        assert!(
            first.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{first}"
        );
        // A new salt each time.
        assert_ne!(first, second);
        assert!(verify("oxleaf-fixture-password-1", &first));
        assert!(verify("oxleaf-fixture-password-1", &second));
        assert!(!verify("oxleaf-fixture-password-2", &first));
        assert!(!verify("oxleaf-fixture-password-1", "not a hash"));
        assert!(!verify_nobody("oxleaf-fixture-password-1"));
    }
}

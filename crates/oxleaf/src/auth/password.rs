//! Admin passwords (docs/spec/editorial-access.md 11.5): the length rule and the Argon2id hash.
//!
//! A password has 12 to 128 characters (Unicode scalar values), is never trimmed, and has no rule
//! about character classes. It travels as a `laravel::hash::Password` and is stored as a
//! `laravel::hash::PasswordHash` holding an Argon2id PHC string
//! (`$argon2id$v=19$m=19456,t=2,p=1$<salt>$<hash>`), computed with the `argon2` crate: the
//! framework's hasher is bcrypt with a 72-byte cap (D-FIT-10; "Framework assumptions to verify"
//! #5, fallback). Hashing and verification run on the blocking pool, so they never hold an async
//! worker, and at most one per core runs at once. A password or a hash never appears in an
//! output, a log or an error.

use std::sync::OnceLock;

use argon2::{Algorithm, Argon2, Params, PasswordHasher as _, PasswordVerifier as _, Version};
use laravel::hash::{Password, PasswordHash};
use tokio::sync::Semaphore;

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

/// The Argon2id hash of a password, with a new random salt, computed on the blocking pool.
///
/// # Errors
///
/// `Internal` when the system has no random bytes or the hash cannot be computed; the message
/// names neither the password nor the hash.
pub(crate) async fn hash(password: &Password) -> Result<PasswordHash, Error> {
    let password = password.clone();
    on_blocking_pool(move || hash_now(password.as_str())).await?
}

/// Whether a password matches a stored hash, checked on the blocking pool. A hash that is not a
/// PHC string matches nothing.
pub(crate) async fn verify(password: &Password, hash: &PasswordHash) -> bool {
    let (password, hash) = (password.clone(), hash.clone());
    on_blocking_pool(move || verify_now(password.as_str(), hash.as_str()))
        .await
        .unwrap_or(false)
}

/// Verifies a password against a hash no user has, and answers false: what sign-in does for an
/// email without a user, so that its timing does not tell which emails exist (11.4 rule 3).
pub(crate) async fn verify_nobody(password: &Password) -> bool {
    let password = password.clone();
    let _ = on_blocking_pool(move || verify_now(password.as_str(), nobody().as_str())).await;
    false
}

/// Runs Argon2 work on the blocking pool, at most [`permits`] at once.
/// `laravel::task::spawn_blocking` carries the app context and the tracing span, but panics
/// outside an app, and provisioning hashes without one (11.11), so such a caller gets Tokio's
/// blocking pool directly.
///
/// Neither pool caps CPU-heavy work below Tokio's default of 512 threads, and the framework
/// leaves the bound to the caller (`laravel-rust-core-0.2.0/src/task.rs:221`). Unauthenticated sign-ins for distinct emails each
/// cost a verification of 19 MiB, so without the bound they could take every core and gigabytes
/// of memory. The permit moves into the closure: a caller that gives up does not free it while
/// the work, which nothing can abort, still runs.
async fn on_blocking_pool<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    let permit = permits()
        .acquire()
        .await
        .map_err(|error| internal(&format!("no permit for the password work: {error}")))?;
    let work = move || {
        let _permit = permit;
        work()
    };
    let task = match laravel::context::Context::current() {
        Some(_) => laravel::task::spawn_blocking(work),
        None => tokio::task::spawn_blocking(work),
    };
    task.await
        .map_err(|error| internal(&format!("the password work did not finish: {error}")))
}

/// The permits of Argon2 work in this process: [`permit_count`] of them.
fn permits() -> &'static Semaphore {
    static PERMITS: OnceLock<Semaphore> = OnceLock::new();
    PERMITS.get_or_init(|| Semaphore::new(permit_count()))
}

/// One permit per core the machine reports, at least one.
fn permit_count() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

fn hasher() -> Argon2<'static> {
    let params = Params::new(MEMORY_KIB, ITERATIONS, PARALLELISM, None)
        .expect("the Argon2id parameters of editorial-access.md 11.5 are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

fn hash_now(password: &str) -> Result<PasswordHash, Error> {
    let mut salt = [0_u8; SALT_BYTES];
    getrandom::fill(&mut salt).map_err(|error| internal(&format!("no random salt: {error}")))?;
    hasher()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .map(|phc| PasswordHash::from(phc.to_string()))
        .map_err(|error| internal(&format!("the password could not be hashed: {error}")))
}

fn verify_now(password: &str, hash: &str) -> bool {
    argon2::PasswordHash::new(hash).is_ok_and(|parsed| {
        hasher()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// A hash of random bytes nobody knows; without random bytes, of a fixed text that is not a valid
/// password (it has 129 characters), so it still matches no accepted password.
fn nobody() -> &'static PasswordHash {
    static NOBODY: OnceLock<PasswordHash> = OnceLock::new();
    NOBODY.get_or_init(|| {
        let mut secret = [0_u8; 32];
        let text = match getrandom::fill(&mut secret) {
            Ok(()) => crate::auth::secret::encode(&secret),
            Err(_) => "x".repeat(MAX_LENGTH as usize + 1),
        };
        hash_now(&text).unwrap_or_else(|_| PasswordHash::from(String::new()))
    })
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
        // Outside an app the work runs on Tokio's blocking pool.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let password = Password::from("oxleaf-fixture-password-1");
        let other = Password::from("oxleaf-fixture-password-2");

        runtime.block_on(async {
            let first = hash(&password).await.expect("a hash");
            let second = hash(&password).await.expect("a hash");

            assert!(
                first
                    .as_str()
                    .starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
                "{}",
                first.as_str()
            );
            assert_eq!(format!("{first:?}"), "PasswordHash([redacted])");
            // A new salt each time.
            assert_ne!(first, second);
            assert!(verify(&password, &first).await);
            assert!(verify(&password, &second).await);
            assert!(!verify(&other, &first).await);
            assert!(!verify(&password, &PasswordHash::from("not a hash")).await);
            assert!(!verify_nobody(&password).await);
        });
    }

    #[test]
    fn no_more_password_work_runs_at_once_than_there_are_permits() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let limit = permit_count();
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));

        runtime.block_on(async {
            let tasks: Vec<_> = (0..limit * 3)
                .map(|_| {
                    let (running, most) = (Arc::clone(&running), Arc::clone(&most));
                    tokio::spawn(on_blocking_pool(move || {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        running.fetch_sub(1, Ordering::SeqCst);
                    }))
                })
                .collect();
            for task in tasks {
                task.await.expect("the task ends").expect("the work ends");
            }
        });

        assert!(limit >= 1);
        assert!(most.load(Ordering::SeqCst) <= limit, "{most:?} > {limit}");
    }
}

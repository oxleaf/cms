//! Where the kit keeps its files, and its two identifiers: the template key and the random name of
//! one test's database.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

/// The workspace the running test belongs to: the nearest directory above the test executable
/// that holds a `Cargo.lock`, or else above the package cargo ran the test for.
///
/// # Panics
///
/// Panics when neither has a `Cargo.lock` above it.
pub(crate) fn workspace_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let executable = std::env::current_exe().ok();
        let package = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
        executable
            .iter()
            .chain(package.iter())
            .find_map(|start| {
                start
                    .ancestors()
                    .find(|directory| directory.join("Cargo.lock").is_file())
            })
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                panic!(
                    "oxleaf::testing found no Cargo.lock above the test executable; \
                     run the tests through cargo"
                )
            })
    })
}

/// `HARNESS_DIR`: the working directory of everything a test writes.
pub(crate) fn harness_dir() -> PathBuf {
    workspace_root().join("target").join("harness")
}

/// A fixed subdirectory of the harness directory, created when it is missing.
///
/// # Panics
///
/// Panics when the directory cannot be created.
pub(crate) fn harness_subdirectory(name: &str) -> PathBuf {
    let directory = harness_dir().join(name);
    std::fs::create_dir_all(&directory)
        .unwrap_or_else(|error| panic!("cannot create {}: {error}", directory.display()));
    directory
}

/// The key of this test binary's templates: the first 12 hex characters of the SHA-256 of the
/// test executable's path, size and modification time. A rebuilt binary has another key, so it
/// never reuses a stale template.
pub(crate) fn template_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        let executable = std::env::current_exe()
            .unwrap_or_else(|error| panic!("cannot find the test executable: {error}"));
        key_of(&executable)
            .unwrap_or_else(|| panic!("cannot read the test executable {}", executable.display()))
    })
}

/// The template key of the executable at `path` as it is now; `None` when it does not exist.
pub(crate) fn key_of(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(metadata.len().to_string());
    hash.update([0]);
    hash.update(format!(
        "{}.{:09}",
        modified.as_secs(),
        modified.subsec_nanos()
    ));
    Some(hex(&hash.finalize())[..12].to_owned())
}

/// Twelve random hex characters: the name of one test's database and directories.
pub(crate) fn random_hex() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // `RandomState` is seeded by the operating system, once per thread; the process id and a
    // counter keep two names of one process apart.
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    format!("{:012x}", hasher.finish() & 0xffff_ffff_ffff)
}

/// Lower-case hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// Every file below `directory`, with its path relative to it (`/` between parts), and its
/// contents, sorted by path.
///
/// # Panics
///
/// Panics when the directory cannot be read or holds a file that is not UTF-8.
pub(crate) fn files_below(directory: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        let entries = std::fs::read_dir(&current)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", current.display()));
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(directory)
                .expect("below the directory")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let contents = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            files.push((relative, contents));
        }
    }
    files.sort();
    files
}

/// The views of a fixture app of the workspace, `fixtures/<app>/resources/views`, copied below
/// `resources/views` of `base`, so the app's binary run with that base path finds them. Nothing
/// happens for an app without views.
///
/// # Panics
///
/// Panics when a view cannot be read or written.
pub(crate) fn copy_app_views(app: &str, base: &Path) {
    let source = workspace_root()
        .join("fixtures")
        .join(app)
        .join("resources")
        .join("views");
    if !source.is_dir() {
        return;
    }
    let target = base.join("resources").join("views");
    for (path, contents) in files_below(&source) {
        let file = target.join(&path);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("cannot create {}: {error}", parent.display()));
        }
        std::fs::write(&file, contents)
            .unwrap_or_else(|error| panic!("cannot write {}: {error}", file.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspace_root_holds_the_lockfile_and_the_harness_directory_is_below_target() {
        assert!(workspace_root().join("Cargo.lock").is_file());
        assert_eq!(harness_dir(), workspace_root().join("target/harness"));
    }

    #[test]
    fn the_template_key_is_twelve_hex_characters_and_stable() {
        let key = template_key();

        assert_eq!(key.len(), 12);
        assert!(
            key.bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_eq!(
            key_of(&std::env::current_exe().expect("the test executable")).as_deref(),
            Some(key)
        );
    }

    #[test]
    fn the_key_follows_the_path_the_size_and_the_modification_time() {
        let directory = harness_subdirectory("tmp").join(format!("key_{}", random_hex()));
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        let first = directory.join("first");
        let second = directory.join("second");
        std::fs::write(&first, b"abc").expect("a file");
        std::fs::copy(&first, &second).expect("a copy");

        let key = key_of(&first).expect("the file exists");
        // Another path with the same content.
        assert_ne!(key_of(&second), Some(key.clone()));
        std::fs::write(&first, b"abcd").expect("a file");
        assert_ne!(key_of(&first), Some(key));
        assert_eq!(key_of(&directory.join("missing")), None);

        std::fs::remove_dir_all(&directory).expect("the scratch directory is removed");
    }

    #[test]
    fn random_names_are_twelve_hex_characters_and_differ() {
        let names: std::collections::HashSet<String> = (0..200).map(|_| random_hex()).collect();

        assert_eq!(names.len(), 200);
        assert!(names.iter().all(|name| {
            name.len() == 12
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        }));
    }

    #[test]
    fn hex_is_lower_case_with_two_characters_per_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    }
}

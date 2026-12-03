//! Recorded experiment outcomes (docs/spec/harness.md 13).
//!
//! Each experiment's slice writes `docs/experiments/<experiment>.json` once. This reader returns
//! what `pnpm harness outcome <experiment> [<key>]` prints, and `None` where that command prints
//! `not recorded`.

use std::path::Path;

use serde_json::Value;

use super::paths;

/// The directory of the result files, below the workspace root.
const EXPERIMENTS_DIRECTORY: &str = "docs/experiments";

/// A recorded experiment outcome, read from `<workspace root>/docs/experiments/`.
///
/// Without a key: the outcome itself when it is a string (`inertia-dual`), else the outcome
/// object as compact JSON (`image-formats`). With a key: that key's value. `None` when the
/// experiment is not recorded or its outcome has no such key.
///
/// # Panics
///
/// Panics when the result file exists and is not JSON.
#[must_use]
pub fn outcome(experiment: &str, key: Option<&str>) -> Option<String> {
    read(
        &paths::workspace_root().join(EXPERIMENTS_DIRECTORY),
        experiment,
        key,
    )
}

/// [`outcome`] for the result files of `directory`.
pub(crate) fn read(directory: &Path, experiment: &str, key: Option<&str>) -> Option<String> {
    let path = directory.join(format!("{experiment}.json"));
    let text = std::fs::read_to_string(&path).ok()?;
    let document: Value = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{} is not JSON: {error}", path.display()));
    let outcome = document.as_object()?.get("outcome")?;
    match key {
        None => Some(as_text(outcome)),
        Some(key) => outcome.as_object()?.get(key).map(as_text),
    }
}

/// A string as it is; anything else as compact JSON, with the keys in the order of the file.
fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A directory with result files, removed when the value is dropped.
    struct Experiments(PathBuf);

    impl Experiments {
        fn new(files: &[(&str, &str)]) -> Self {
            let directory =
                paths::harness_subdirectory("tmp").join(format!("outcome_{}", paths::random_hex()));
            std::fs::create_dir_all(&directory).expect("a scratch directory");
            for (name, content) in files {
                std::fs::write(directory.join(name), content).expect("a result file");
            }
            Self(directory)
        }
    }

    impl Drop for Experiments {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const IMAGE_FORMATS: &str = r#"{
        "experiment": "image-formats",
        "recorded_at": "2026-12-04T03:10:00Z",
        "outcome": { "avif": "on", "webp-lossy": "off", "avif-asm": "off" },
        "steps": [{ "ac": "AC-IMGFMT-01", "pass": true, "measurements": {} }]
    }"#;

    const INERTIA_DUAL: &str = r#"{
        "experiment": "inertia-dual",
        "recorded_at": "2026-12-04T03:10:00Z",
        "outcome": "spa",
        "steps": [{ "ac": "AC-DUAL-01", "pass": true, "measurements": {} }]
    }"#;

    #[test]
    fn a_missing_file_is_not_recorded() {
        let experiments = Experiments::new(&[("image-formats.json", IMAGE_FORMATS)]);

        assert_eq!(read(&experiments.0, "inertia-dual", None), None);
        assert_eq!(read(&experiments.0, "inertia-dual", Some("avif")), None);
    }

    #[test]
    fn a_string_outcome_is_returned_as_it_is() {
        let experiments = Experiments::new(&[("inertia-dual.json", INERTIA_DUAL)]);

        assert_eq!(
            read(&experiments.0, "inertia-dual", None).as_deref(),
            Some("spa")
        );
        // A string has no keys.
        assert_eq!(read(&experiments.0, "inertia-dual", Some("avif")), None);
    }

    #[test]
    fn an_object_outcome_is_read_by_key_or_returned_as_compact_json_in_file_order() {
        let experiments = Experiments::new(&[("image-formats.json", IMAGE_FORMATS)]);

        assert_eq!(
            read(&experiments.0, "image-formats", Some("avif")).as_deref(),
            Some("on")
        );
        assert_eq!(
            read(&experiments.0, "image-formats", Some("webp-lossy")).as_deref(),
            Some("off")
        );
        assert_eq!(read(&experiments.0, "image-formats", Some("jpeg-xl")), None);
        assert_eq!(
            read(&experiments.0, "image-formats", None).as_deref(),
            Some(r#"{"avif":"on","webp-lossy":"off","avif-asm":"off"}"#)
        );
    }

    #[test]
    fn a_file_without_an_outcome_is_not_recorded() {
        let experiments = Experiments::new(&[
            ("inertia-dual.json", r#"{ "experiment": "inertia-dual" }"#),
            ("image-formats.json", "[]"),
        ]);

        assert_eq!(read(&experiments.0, "inertia-dual", None), None);
        assert_eq!(read(&experiments.0, "image-formats", None), None);
    }

    #[test]
    #[should_panic(expected = "is not JSON")]
    fn a_file_that_is_not_json_panics() {
        let experiments = Experiments::new(&[("inertia-dual.json", "spa")]);

        let _ = read(&experiments.0, "inertia-dual", None);
    }
}

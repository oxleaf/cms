//! The compile-fail runner (docs/spec/harness.md 3.5).
//!
//! A `compile-fail` check is a case file `tests/compile-fail/ac_<prefix>_<nn>_<words>.rs` plus
//! its committed snapshot, the same name with the extension `.stderr`. The case file starts with
//! one or more lines `// expect: <text>`; each text is a substring its AC states.
//!
//! The crate's `tests/ac.rs` has one test function for all of its cases:
//!
//! ```ignore
//! #[test]
//! fn compile_fail_cases() {
//!     oxleaf::testing::compile_fail::run(env!("CARGO_MANIFEST_DIR"), |cases| {
//!         trybuild::TestCases::new().compile_fail(cases);
//!     });
//! }
//! ```
//!
//! A case passes when compilation fails and the compiler output equals the snapshot. A snapshot
//! is written (`TRYBUILD=overwrite`) only by the slice that adds or changes the case.

use std::path::{Path, PathBuf};

use super::{Db, current_db};

/// The case files of a crate, relative to its manifest directory.
pub const CASES: &str = "tests/compile-fail/ac_*.rs";

/// The directory of the case files, relative to the crate's manifest directory.
const DIRECTORY: &str = "tests/compile-fail";

/// How a case file states what its snapshot must contain.
const EXPECT: &str = "// expect: ";

/// Runs a crate's compile-fail cases: calls `compile` with [`CASES`], then asserts for every
/// case file that its `.stderr` snapshot contains every `expect` text.
///
/// It returns at once when `OXLEAF_TEST_DB` is `postgres`: the cases need no database, so they
/// run once, in the SQLite run.
///
/// # Panics
///
/// Panics when a case has no `expect` line or no snapshot, or when a snapshot lacks an `expect`
/// text. `compile` panics when a case compiles or its output differs from the snapshot.
pub fn run(crate_directory: impl AsRef<Path>, compile: impl FnOnce(&str)) {
    if current_db() == Db::Postgres {
        return;
    }
    compile(CASES);
    let problems = snapshot_problems(crate_directory.as_ref());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// What is wrong with the snapshots of the crate's cases; empty when nothing is.
fn snapshot_problems(crate_directory: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for case in case_files(&crate_directory.join(DIRECTORY)) {
        let name = case
            .strip_prefix(crate_directory)
            .unwrap_or(&case)
            .display()
            .to_string();
        let Ok(source) = std::fs::read_to_string(&case) else {
            problems.push(format!("{name} cannot be read"));
            continue;
        };
        let expected = expectations(&source);
        if expected.is_empty() {
            problems.push(format!(
                "{name} does not start with a line `{EXPECT}<text>`"
            ));
        }
        let Ok(snapshot) = std::fs::read_to_string(case.with_extension("stderr")) else {
            problems.push(format!("{name} has no .stderr snapshot"));
            continue;
        };
        for text in expected {
            if !snapshot.contains(text) {
                problems.push(format!("the snapshot of {name} does not contain `{text}`"));
            }
        }
    }
    problems
}

/// The files `ac_*.rs` of the directory, sorted.
fn case_files(directory: &Path) -> Vec<PathBuf> {
    let mut cases: Vec<PathBuf> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|extension| extension == "rs")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("ac_"))
        })
        .collect();
    cases.sort();
    cases
}

/// The texts of the `// expect: ` lines a case file starts with.
fn expectations(source: &str) -> Vec<&str> {
    source
        .lines()
        .map_while(|line| line.strip_prefix(EXPECT))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::paths;
    use super::*;

    /// A crate directory with case files, removed when the value is dropped.
    struct Crate(PathBuf);

    impl Crate {
        fn new(files: &[(&str, &str)]) -> Self {
            let root = paths::harness_subdirectory("tmp")
                .join(format!("compile_fail_{}", paths::random_hex()));
            std::fs::create_dir_all(root.join(DIRECTORY)).expect("a scratch directory");
            for (name, content) in files {
                std::fs::write(root.join(DIRECTORY).join(name), content).expect("a case file");
            }
            Self(root)
        }
    }

    impl Drop for Crate {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_expect_lines_are_the_ones_a_case_starts_with() {
        assert_eq!(
            expectations(
                "// expect: first\n// expect:  second text \nfn main() {}\n// expect: late\n"
            ),
            ["first", "second text"]
        );
        assert!(expectations("fn main() {}\n// expect: late\n").is_empty());
        assert!(expectations("// expect: \nfn main() {}\n").is_empty());
    }

    #[test]
    fn a_snapshot_that_holds_every_expect_text_has_no_problem() {
        let krate = Crate::new(&[
            (
                "ac_demo_01_x.rs",
                "// expect: one\n// expect: two\nfn main() {}\n",
            ),
            ("ac_demo_01_x.stderr", "error: one and two\n"),
            // Not a case: the name does not start with `ac_`.
            ("helper.rs", "fn main() {}\n"),
        ]);

        assert_eq!(snapshot_problems(&krate.0), Vec::<String>::new());
    }

    #[test]
    fn a_missing_text_a_missing_snapshot_and_a_missing_expect_line_are_problems() {
        let krate = Crate::new(&[
            (
                "ac_demo_01_x.rs",
                "// expect: one\n// expect: two\nfn main() {}\n",
            ),
            ("ac_demo_01_x.stderr", "error: one\n"),
            ("ac_demo_02_y.rs", "// expect: three\nfn main() {}\n"),
            ("ac_demo_03_z.rs", "fn main() {}\n"),
            ("ac_demo_03_z.stderr", "error\n"),
        ]);

        assert_eq!(
            snapshot_problems(&krate.0),
            [
                "the snapshot of tests/compile-fail/ac_demo_01_x.rs does not contain `two`",
                "tests/compile-fail/ac_demo_02_y.rs has no .stderr snapshot",
                "tests/compile-fail/ac_demo_03_z.rs does not start with a line `// expect: <text>`",
            ]
        );
    }
}

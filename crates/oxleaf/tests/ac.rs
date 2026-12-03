//! The one integration-test binary of the crate (docs/spec/harness.md 3.1): one module per AC
//! prefix in `tests/ac/<prefix in lower case>.rs`.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`; tests of the kit
//! itself carry none.

#[path = "ac/bench.rs"]
mod bench;
#[path = "ac/harn.rs"]
mod harn;

/// Runs the crate's compile-fail cases (docs/spec/harness.md 3.5): every
/// `tests/compile-fail/ac_*.rs` must fail to compile with the output of its `.stderr` snapshot,
/// and the snapshot must contain every `// expect: ` text of the case.
#[test]
fn compile_fail_cases() {
    oxleaf::testing::compile_fail::run(env!("CARGO_MANIFEST_DIR"), |cases| {
        trybuild::TestCases::new().compile_fail(cases);
    });
}

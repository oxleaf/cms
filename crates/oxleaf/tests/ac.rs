//! The one integration-test binary of the crate (docs/spec/harness.md 3.1): one module per AC
//! prefix in `tests/ac/<prefix in lower case>.rs`.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`; tests of the kit
//! itself carry none.

#[path = "ac/action.rs"]
mod action;
#[path = "ac/atok.rs"]
mod atok;
#[path = "ac/audlog.rs"]
mod audlog;
#[path = "ac/bench.rs"]
mod bench;
#[path = "ac/cli.rs"]
mod cli;
#[path = "ac/dbpar.rs"]
mod dbpar;
#[path = "ac/fixt.rs"]
mod fixt;
#[path = "ac/ftype.rs"]
mod ftype;
#[path = "ac/harn.rs"]
mod harn;
#[path = "ac/host.rs"]
mod host;
#[path = "ac/hosting.rs"]
mod hosting;
#[path = "ac/ident.rs"]
mod ident;
#[path = "ac/index.rs"]
mod index;
#[path = "ac/install.rs"]
mod install;
#[path = "ac/mcp.rs"]
mod mcp;
#[path = "ac/msite.rs"]
mod msite;
#[path = "ac/panel.rs"]
mod panel;
#[path = "ac/rbac.rs"]
mod rbac;
#[path = "ac/relidx.rs"]
mod relidx;
#[path = "ac/rtext.rs"]
mod rtext;
#[path = "ac/schema.rs"]
mod schema;
/// The test schemas of the specs (content-model.md 13 and the "Test schemas" sections), shared
/// by the modules of every prefix.
#[path = "ac/schemas/mod.rs"]
mod schemas;
#[path = "ac/store.rs"]
mod store;
#[path = "ac/tmode.rs"]
mod tmode;

/// Runs the crate's compile-fail cases (docs/spec/harness.md 3.5): every
/// `tests/compile-fail/ac_*.rs` must fail to compile with the output of its `.stderr` snapshot,
/// and the snapshot must contain every `// expect: ` text of the case.
#[test]
fn compile_fail_cases() {
    oxleaf::testing::compile_fail::run(env!("CARGO_MANIFEST_DIR"), |cases| {
        trybuild::TestCases::new().compile_fail(cases);
    });
}

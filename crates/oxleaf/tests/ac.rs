//! The one integration-test binary of the crate: one module per AC prefix in `tests/ac/<prefix in
//! lower case>.rs`.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`; tests of the kit
//! itself carry none.

#[path = "ac/abuild.rs"]
mod abuild;
#[path = "ac/action.rs"]
mod action;
#[path = "ac/adata.rs"]
mod adata;
/// The requests and the page state of the admin's routes, shared by the admin prefixes.
#[path = "ac/admin_support.rs"]
mod admin_support;
#[path = "ac/afold.rs"]
mod afold;
#[path = "ac/aform.rs"]
mod aform;
#[path = "ac/ai18n.rs"]
mod ai18n;
#[path = "ac/aprev.rs"]
mod aprev;
#[path = "ac/ares.rs"]
mod ares;
#[path = "ac/aslot.rs"]
mod aslot;
/// The test files and phrases of the asset ACs, shared by the modules of every prefix.
#[path = "ac/assets_support.rs"]
mod assets_support;
#[path = "ac/ast.rs"]
mod ast;
#[path = "ac/astate.rs"]
mod astate;
#[path = "ac/atheme.rs"]
mod atheme;
#[path = "ac/atok.rs"]
mod atok;
#[path = "ac/audlog.rs"]
mod audlog;
#[path = "ac/ause.rs"]
mod ause;
#[path = "ac/bench.rs"]
mod bench;
#[path = "ac/bin.rs"]
mod bin;
#[path = "ac/cache.rs"]
mod cache;
#[path = "ac/cli.rs"]
mod cli;
#[path = "ac/conc.rs"]
mod conc;
#[path = "ac/dbpar.rs"]
mod dbpar;
#[path = "ac/draft.rs"]
mod draft;
#[path = "ac/embed.rs"]
mod embed;
#[path = "ac/fixt.rs"]
mod fixt;
#[path = "ac/follow.rs"]
mod follow;
#[path = "ac/fts.rs"]
mod fts;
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
#[path = "ac/imgfmt.rs"]
mod imgfmt;
#[path = "ac/index.rs"]
mod index;
#[cfg(feature = "inertia")]
#[path = "ac/inertia.rs"]
mod inertia;
#[path = "ac/install.rs"]
mod install;
#[path = "ac/l10n.rs"]
mod l10n;
#[path = "ac/ltree.rs"]
mod ltree;
#[path = "ac/make.rs"]
mod make;
#[path = "ac/mcp.rs"]
mod mcp;
#[path = "ac/migr.rs"]
mod migr;
#[cfg(feature = "minijinja")]
#[path = "ac/mj.rs"]
mod mj;
#[path = "ac/msite.rs"]
mod msite;
#[path = "ac/panel.rs"]
mod panel;
#[path = "ac/publish.rs"]
mod publish;
#[path = "ac/pvw.rs"]
mod pvw;
#[path = "ac/query.rs"]
mod query;
#[path = "ac/rbac.rs"]
mod rbac;
#[path = "ac/redirect.rs"]
mod redirect;
#[path = "ac/relidx.rs"]
mod relidx;
#[path = "ac/render.rs"]
mod render;
#[path = "ac/revision.rs"]
mod revision;
#[path = "ac/robots.rs"]
mod robots;
#[path = "ac/route.rs"]
mod route;
#[path = "ac/rtext.rs"]
mod rtext;
#[path = "ac/rtr.rs"]
mod rtr;
#[path = "ac/sched.rs"]
mod sched;
#[path = "ac/schema.rs"]
mod schema;
/// The test schemas, shared by the modules of every prefix.
#[path = "ac/schemas/mod.rs"]
mod schemas;
#[path = "ac/sdiff.rs"]
mod sdiff;
#[path = "ac/seo.rs"]
mod seo;
#[path = "ac/shared.rs"]
mod shared;
#[path = "ac/sitemap.rs"]
mod sitemap;
#[path = "ac/store.rs"]
mod store;
#[path = "ac/strings.rs"]
mod strings;
#[path = "ac/structure.rs"]
mod structure;
#[path = "ac/tmode.rs"]
mod tmode;
#[path = "ac/transl.rs"]
mod transl;
#[path = "ac/tsgen.rs"]
mod tsgen;
#[path = "ac/upload.rs"]
mod upload;
#[path = "ac/vtier.rs"]
mod vtier;
#[path = "ac/xform.rs"]
mod xform;

/// Runs the crate's compile-fail cases: every `tests/compile-fail/ac_*.rs` must fail to compile
/// with the output of its `.stderr` snapshot, and the snapshot must contain every `// expect: `
/// text of the case.
#[test]
fn compile_fail_cases() {
    oxleaf::testing::compile_fail::run(env!("CARGO_MANIFEST_DIR"), |cases| {
        trybuild::TestCases::new().compile_fail(cases);
    });
}

// expect: Fn(&mut Oxleaf)
//
// AC-HARN-25: `TestAppBuilder::configure` takes the registration function of a site, as
// `src/oxleaf.rs` holds it. A number is no such function.

fn main() {
    let _ = oxleaf::testing::TestApp::builder().configure(42);
}

use std::process::ExitCode;

// The skeleton's `mimalloc` allocator is left out: its `-sys` crate has a `links` value, which the
// production shape of an Oxleaf app may only carry through the framework (AC-HARN-08).
fn main() -> ExitCode {
    fixture_inertia_react::app::configure().run()
}

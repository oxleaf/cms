// `laravel::embed!("admin-dist")` embeds the built admin bundle; a new build writes a new
// `manifest.json`, so the crate compiles again with the new files.
//
// `laravel::db::migrations!` embeds the files of a migration directory when the crate compiles. A
// file that is added or removed changes no Rust source, so the directories are watched here: the
// crate's own, and those of the test extensions of the integration tests.
fn main() {
    println!("cargo::rerun-if-changed=admin-dist/manifest.json");
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=tests/ac/schemas/migrations");
}

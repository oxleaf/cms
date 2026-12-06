// `laravel::db::migrations!` embeds the files of `database/migrations` when the crate compiles. A
// file that is added or removed changes no Rust source, so the directory is watched here.
fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
}

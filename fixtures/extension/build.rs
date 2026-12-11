// `laravel::db::migrations!` reads `database/migrations` at compile time: a new or changed migration
// file rebuilds the crate.
fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
}

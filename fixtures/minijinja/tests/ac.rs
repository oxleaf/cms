//! The `minijinja` binary with the fixture extension `Shop`, run against kit apps: its commands, the
//! extension's migration under `OXLEAF_FIXTURE=ux`, and the resource descriptions it writes.

use oxleaf::testing::{CommandOutput, Db, Fixture, TestApp};
use serde_json::{Value, json};

/// A kit app over an empty migrated database with `OXLEAF_FIXTURE=ux`, into which the `minijinja`
/// binary runs its own migrations (the extension's among them) and loads the `ux` seed.
async fn minijinja_with_the_ux_seed() -> TestApp {
    let app = TestApp::builder().env("OXLEAF_FIXTURE", "ux").build().await;
    let migrated = app
        .bin("minijinja")
        .args(&["migrate", "--force"])
        .run()
        .await;
    assert_eq!(migrated.exit_code, 0, "{migrated:?}");
    let loaded = app
        .bin("minijinja")
        .args(&["oxleaf:fixture:load", "ux"])
        .run()
        .await;
    assert_eq!(loaded.exit_code, 0, "{loaded:?}");
    app
}

fn json_of(output: &CommandOutput) -> Value {
    serde_json::from_str(&output.stdout)
        .unwrap_or_else(|error| panic!("JSON on standard output ({error}): {output:?}"))
}

/// The names of the tables of the app's SQLite database.
async fn tables(app: &TestApp) -> Vec<String> {
    app.database()
        .query(
            "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
            &[],
        )
        .await
        .into_iter()
        .filter_map(|row| row["name"].as_str().map(str::to_owned))
        .collect()
}

#[laravel::test]
async fn ac_fixt_31_the_extension_survives_the_ux_registration() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = minijinja_with_the_ux_seed().await;

    let listed = app
        .bin("minijinja")
        .args(&["oxleaf:shop-variant:list", "--as", "ada@oxleaf.test"])
        .run()
        .await;

    assert_eq!(listed.exit_code, 0, "{listed:?}");
    let page = json_of(&listed);
    assert_eq!(page["total"], 0, "{page:#}");
    assert_eq!(page["items"], json!([]), "{page:#}");
    let tables = tables(&app).await;
    assert!(tables.contains(&"shop_variants".to_owned()), "{tables:?}");
}

#[laravel::test]
async fn ac_aext_14_the_shop_commands_create_and_list_a_variant() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = minijinja_with_the_ux_seed().await;
    let leaf = oxleaf::testing::fixture_id("leaf.helloOxleaf").to_string();

    let created = app
        .bin("minijinja")
        .args(&[
            "oxleaf:shop-variant:create",
            "--as",
            "ada@oxleaf.test",
            "--leaf",
            &leaf,
            "--sku",
            "HO-CLI",
            "--label",
            "Cli",
            "--price",
            "100",
        ])
        .run()
        .await;
    let listed = app
        .bin("minijinja")
        .args(&[
            "oxleaf:shop-variant:list",
            "--as",
            "ada@oxleaf.test",
            "--leaf",
            &leaf,
        ])
        .run()
        .await;
    let audit = app
        .bin("minijinja")
        .args(&["oxleaf:audit:list", "--as", "ada@oxleaf.test"])
        .run()
        .await;

    assert_eq!(created.exit_code, 0, "{created:?}");
    assert_eq!(listed.exit_code, 0, "{listed:?}");
    let page = json_of(&listed);
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{page:#}");
    assert_eq!(items[0]["sku"], "HO-CLI");
    assert_eq!(audit.exit_code, 0, "{audit:?}");
    let entries = json_of(&audit);
    let newest = &entries["items"][0];
    assert_eq!(newest["code"], "shop.variant_created", "{entries:#}");
    assert_eq!(newest["source"], "cli", "{newest:#}");
    assert_eq!(newest["target"]["kind"], "shop.variant", "{newest:#}");
    assert_eq!(newest["target"]["label"], "HO-CLI", "{newest:#}");
}

/// A new empty directory below the harness's temporary directory.
fn empty_directory(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let directory = root
        .join("target/harness/tmp")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a temporary directory");
    directory
}

/// The names of the files in a directory, sorted.
fn files(directory: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .expect("the directory")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[laravel::test]
async fn ac_ares_17_the_resource_descriptions_with_and_without_extensions() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let shop = TestApp::fixture(Fixture::Ux).await;
    let starter = TestApp::fixture(Fixture::Ux).await;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let first = empty_directory("ares17-a");
    let second = empty_directory("ares17-b");
    let core = empty_directory("ares17-c");

    let runs = [&first, &second].map(|directory| {
        shop.bin("minijinja").args(&[
            "oxleaf:admin:contract",
            "--out",
            directory.to_str().expect("a UTF-8 path"),
            "--resources-only",
        ])
    });
    let [one, two] = runs;
    let one = one.run().await;
    let two = two.run().await;
    let snapshots = starter
        .bin("starter")
        .args(&[
            "oxleaf:admin:contract",
            "--out",
            core.to_str().expect("a UTF-8 path"),
            "--snapshots",
            "--vectors",
            "admin/tests/vectors/inputs.json",
        ])
        .run()
        .await;

    assert_eq!(one.exit_code, 0, "{one:?}");
    assert_eq!(two.exit_code, 0, "{two:?}");
    assert_eq!(files(&first), ["resources.gen.ext.json"]);
    assert_eq!(files(&second), ["resources.gen.ext.json"]);
    let written = std::fs::read(first.join("resources.gen.ext.json")).expect("written");
    let again = std::fs::read(second.join("resources.gen.ext.json")).expect("written");
    let committed = std::fs::read(root.join("admin/tests/fixtures/resources.gen.ext.json"))
        .expect("the committed file");
    assert_eq!(written, again);
    assert_eq!(
        written, committed,
        "admin/tests/fixtures/resources.gen.ext.json is out of date"
    );
    let described: Value = serde_json::from_slice(&written).expect("JSON");
    assert!(
        described["resources"]
            .as_array()
            .expect("resources")
            .iter()
            .any(|entry| entry["handle"] == "shop.variants"),
        "{described:#}"
    );

    assert_eq!(snapshots.exit_code, 0, "{snapshots:?}");
    let core_resources = std::fs::read(core.join("resources.gen.json")).expect("written");
    let committed = std::fs::read(root.join("admin/tests/fixtures/resources.gen.json"))
        .expect("the committed file");
    assert_eq!(
        core_resources, committed,
        "admin/tests/fixtures/resources.gen.json is out of date"
    );
    let core_described: Value = serde_json::from_slice(&core_resources).expect("JSON");
    assert!(
        core_described["resources"]
            .as_array()
            .expect("resources")
            .iter()
            .all(|entry| entry["namespace"].is_null()),
        "{core_described:#}"
    );
    let contract: Value =
        serde_json::from_slice(&std::fs::read(core.join("contract.gen.json")).expect("written"))
            .expect("JSON");
    assert!(contract["reads"].get("resource_describe").is_some());
    for directory in [first, second, core] {
        let _ = std::fs::remove_dir_all(directory);
    }
}

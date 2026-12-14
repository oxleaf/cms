//! The `minijinja` app: its pages, rendered from its views with the `ux` seed, and its binary with
//! the fixture extension `Shop`, run against kit apps: its commands, the extension's migration
//! under `OXLEAF_FIXTURE=ux`, and the resource descriptions it writes.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`.

use std::path::Path;

use oxleaf::testing::{CommandOutput, Db, Fixture, HtmlElement, HtmlPage, TestApp, TestResponse};
use serde_json::{Value, json};

/// The app's own registration with the `ux` seed and the app's views, as its binary serves them.
async fn served() -> TestApp {
    TestApp::builder()
        .configure(fixture_minijinja::oxleaf::configure)
        .provider(fixture_extension::ShopServiceProvider)
        .seed(Fixture::Ux)
        .views_from(Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/views"))
        .build()
        .await
}

async fn get(app: &TestApp, site: &str, path: &str) -> TestResponse {
    app.request("GET", path).site(site).send().await
}

/// The text of the only element with this tag; fails when there is not exactly one.
fn only_text(page: &HtmlPage, tag: &str, html: &str) -> String {
    let found = page.all(tag);
    assert_eq!(found.len(), 1, "one {tag}: {html}");
    page.text(found[0])
}

/// The element with `data-oxleaf-field="{field}"`.
fn field<'a>(page: &'a HtmlPage, name: &str, html: &str) -> &'a HtmlElement {
    page.find_attr("data-oxleaf-field", name)
        .unwrap_or_else(|| panic!("no data-oxleaf-field=\"{name}\": {html}"))
}

/// The texts of the links of the `nav` named "Main menu".
fn main_menu_links(page: &HtmlPage, html: &str) -> Vec<String> {
    let navs: Vec<&HtmlElement> = page
        .all("nav")
        .into_iter()
        .filter(|nav| nav.attr("aria-label") == Some("Main menu"))
        .collect();
    assert_eq!(navs.len(), 1, "one nav named Main menu: {html}");
    page.inside(navs[0])
        .into_iter()
        .filter(|element| element.tag == "a" && element.attr("href").is_some())
        .map(|link| page.text(link))
        .collect()
}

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

#[laravel::test]
async fn ac_mj_11_the_about_page_follows_the_site_rendering_contract() {
    let app = served().await;

    let response = get(&app, "demo-en", "/about").await;

    assert_eq!(response.status, 200, "{}", response.text());
    let html = response.text();
    let page = HtmlPage::parse(&html);
    assert_eq!(only_text(&page, "h1", &html), "About us");
    let blocks: Vec<&str> = page
        .with_attr("data-oxleaf-block")
        .into_iter()
        .filter_map(|element| element.attr("data-oxleaf-block"))
        .collect();
    assert_eq!(
        blocks,
        [
            "hero", "text", "columns", "column", "text", "column", "text", "image", "quote", "cta"
        ],
        "{html}"
    );
    let quote_uid = app.id("uid.aboutQuote").to_string();
    let quote = page
        .find_attr("data-oxleaf-uid", &quote_uid)
        .unwrap_or_else(|| panic!("no element for {quote_uid}: {html}"));
    assert_eq!(quote.tag, "blockquote", "{html}");
    assert!(
        page.text(quote).contains("Fast to run, fast to ship."),
        "{html}"
    );
    assert_eq!(main_menu_links(&page, &html), ["Home", "About us", "News"]);
}

#[laravel::test]
async fn ac_mj_12_the_article_page_marks_its_summary_and_body() {
    let app = served().await;

    let response = get(&app, "demo-en", "/news/hello-oxleaf").await;

    assert_eq!(response.status, 200, "{}", response.text());
    let html = response.text();
    let page = HtmlPage::parse(&html);
    let summary = field(&page, "summary", &html);
    assert_eq!(page.text(summary), "Our first article.", "{html}");
    let body = field(&page, "body", &html);
    let paragraphs: Vec<String> = page
        .inside(body)
        .into_iter()
        .filter(|element| element.tag == "p")
        .map(|paragraph| page.text(paragraph))
        .collect();
    assert!(
        paragraphs.iter().any(|text| text == "Welcome to Oxleaf."),
        "{paragraphs:?}: {html}"
    );
}

#[laravel::test]
async fn ac_mj_13_a_preview_url_renders_the_working_draft_without_a_bridge() {
    let app = served().await;
    let preview = app
        .as_user("ada")
        .read_json(
            "preview_url",
            json!({ "leaf": app.id("leaf.helloOxleaf"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads the preview URL");
    let url = preview["url"].as_str().expect("a url");
    let path = url
        .strip_prefix("http://localhost:8000")
        .unwrap_or_else(|| panic!("a URL of demo-en: {url}"));

    let response = get(&app, "demo-en", path).await;

    assert_eq!(response.status, 200, "{}", response.text());
    let html = response.text();
    let page = HtmlPage::parse(&html);
    let summary = field(&page, "summary", &html);
    assert_eq!(
        page.text(summary),
        "Updated by the content agent.",
        "{html}"
    );
    let root = page.all("html");
    assert_eq!(root.len(), 1, "{html}");
    assert_eq!(root[0].attr("data-oxleaf-preview"), None, "{html}");
    assert_eq!(root[0].attr("data-oxleaf-preview-seq"), None, "{html}");
    assert_eq!(preview["mode"], "autosave-reload", "{preview:#}");
}

#[laravel::test]
async fn ac_route_19_a_json_request_gets_the_html_page() {
    let app = served().await;

    let response = app
        .request("GET", "/about")
        .site("demo-en")
        .header("accept", "application/json")
        .send()
        .await;

    assert_eq!(response.status, 200, "{}", response.text());
    let content_type = response.header("content-type").unwrap_or_default();
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(
        serde_json::from_slice::<Value>(&response.body).is_err(),
        "{}",
        response.text()
    );
}

#[laravel::test]
async fn ac_fixt_24_the_article_page_has_the_contract_and_no_script() {
    let app = served().await;

    let response = get(&app, "demo-en", "/news/hello-oxleaf").await;

    assert_eq!(response.status, 200, "{}", response.text());
    let html = response.text();
    let page = HtmlPage::parse(&html);
    assert_eq!(only_text(&page, "h1", &html), "Hello Oxleaf");
    let summary = field(&page, "summary", &html);
    assert_eq!(page.text(summary), "Our first article.", "{html}");
    field(&page, "body", &html);
    assert_eq!(main_menu_links(&page, &html), ["Home", "About us", "News"]);
    assert!(page.all("script").is_empty(), "{html}");
}

#[laravel::test]
async fn the_not_found_page_has_the_menu_and_the_status() {
    let app = served().await;

    let response = get(&app, "demo-en", "/does-not-exist").await;

    assert_eq!(response.status, 404, "{}", response.text());
    let html = response.text();
    let page = HtmlPage::parse(&html);
    assert_eq!(main_menu_links(&page, &html), ["Home", "About us", "News"]);
    assert_eq!(page.all("h1").len(), 1, "{html}");
}

#[laravel::test]
async fn every_page_view_renders_its_published_leaves() {
    let app = served().await;

    for (path, title) in [
        ("/", "Home"),
        ("/categories/product", "Product"),
        ("/about/team", "Team"),
    ] {
        let response = get(&app, "demo-en", path).await;
        assert_eq!(response.status, 200, "{path}: {}", response.text());
        let html = response.text();
        let page = HtmlPage::parse(&html);
        assert_eq!(only_text(&page, "h1", &html), title, "{path}");
    }
}

#[laravel::test]
async fn ac_cache_02_site_responses_set_no_cookies() {
    let app = served().await;
    for (path, status) in [("/about", 200), ("/does-not-exist", 404)] {
        let response = app.request("GET", path).site("demo-en").send().await;
        assert_eq!(response.status, status, "{}", response.text());
        assert_eq!(response.header("set-cookie"), None, "{path}");
    }
}

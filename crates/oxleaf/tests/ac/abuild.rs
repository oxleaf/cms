//! ABUILD: the admin bundle, its embedding and how the crate serves it.

use std::path::{Path, PathBuf};

use oxleaf::admin::AdminBundle;
use oxleaf::testing::{Db, Fixture, TestApp, TestResponse};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::admin_support::{attributes, boot, elements, get, id, post};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `build.json` of the built bundle.
fn build_info() -> Value {
    let text = std::fs::read_to_string(root().join("crates/oxleaf/admin-dist/build.json"))
        .expect("the admin bundle is built");
    serde_json::from_str(&text).expect("build.json is JSON")
}

/// Whether the gzip and Brotli bodies decode to the plain body: Node's zlib decodes them.
fn decodes_to(plain: &[u8], gzip: &[u8], brotli: &[u8]) -> bool {
    let dir = std::env::temp_dir().join(format!(
        "oxleaf-encodings-{}-{}",
        std::process::id(),
        plain.len()
    ));
    std::fs::create_dir_all(&dir).expect("a directory");
    for (name, bytes) in [("plain", plain), ("gzip", gzip), ("brotli", brotli)] {
        std::fs::write(dir.join(name), bytes).expect("written");
    }
    let script = "const z=require('node:zlib'),f=require('node:fs'),[d]=process.argv.slice(1);\
                  const p=f.readFileSync(d+'/plain');\
                  const same=z.gunzipSync(f.readFileSync(d+'/gzip')).equals(p)&&\
                  z.brotliDecompressSync(f.readFileSync(d+'/brotli')).equals(p);\
                  process.exit(same?0:1)";
    let status = std::process::Command::new("node")
        .args(["-e", script, dir.to_str().expect("a path")])
        .status()
        .expect("node runs");
    std::fs::remove_dir_all(&dir).expect("removed");
    status.success()
}

/// The URLs the shell loads: every `link` `href` and the module script's `src`.
fn loaded_urls(html: &str) -> Vec<String> {
    let mut urls = attributes(html, "link", "href");
    urls.extend(
        elements(html, "script")
            .iter()
            .filter(|element| element.contains("type=\"module\""))
            .filter_map(|element| {
                let start = element.find("src=\"")? + 5;
                Some(element[start..start + element[start..].find('"')?].to_owned())
            }),
    );
    urls
}

async fn fetch(app: &TestApp, url: &str, encoding: Option<&str>) -> TestResponse {
    let request = app.request("GET", url);
    match encoding {
        Some(encoding) => request.header("accept-encoding", encoding).send().await,
        None => request.send().await,
    }
}

#[laravel::test]
async fn ac_abuild_11_the_sign_in_shell_loads_one_module_and_no_inline_script() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, None, "/admin/login").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(response.header("cache-control"), Some("no-store"));
    let html = response.text();
    assert_eq!(html.matches("id=\"oxleaf-admin\"").count(), 1);
    let scripts = elements(&html, "script");
    let modules: Vec<&&str> = scripts
        .iter()
        .filter(|element| element.contains("type=\"module\""))
        .collect();
    assert_eq!(modules.len(), 1, "{scripts:?}");
    assert!(
        modules[0].contains("src=\"/admin/_static/assets/main-"),
        "{}",
        modules[0]
    );
    let boots: Vec<&&str> = scripts
        .iter()
        .filter(|element| {
            element.contains("id=\"oxleaf-boot\"") && element.contains("type=\"application/json\"")
        })
        .collect();
    assert_eq!(boots.len(), 1, "{scripts:?}");
    assert_eq!(scripts.len(), 2, "{scripts:?}");
    let attribute = on_attribute(&html);
    assert!(
        attribute.is_none(),
        "an event handler attribute: {attribute:?}"
    );
}

/// The first attribute whose name starts with `on`, in any tag.
fn on_attribute(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let tag_end = rest[start..]
            .find('>')
            .map_or(rest.len(), |end| start + end);
        let tag = &rest[start..tag_end];
        for part in tag.split_whitespace().skip(1) {
            let name = part
                .split('=')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if name.starts_with("on") {
                return Some(part.to_owned());
            }
        }
        rest = &rest[tag_end.min(rest.len())..];
        if rest.len() <= 1 {
            break;
        }
        rest = &rest[1..];
    }
    None
}

#[laravel::test]
async fn ac_abuild_12_bundle_files_are_cached_and_precompressed() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let html = get(&app, None, "/admin/login").await.text();
    let urls = loaded_urls(&html);
    assert!(urls.len() >= 4, "{urls:?}");

    for url in urls {
        let plain = fetch(&app, &url, None).await;
        let gzip = fetch(&app, &url, Some("gzip")).await;
        let brotli = fetch(&app, &url, Some("br, gzip")).await;
        let png = url.ends_with(".png");

        for response in [&plain, &gzip, &brotli] {
            assert_eq!(response.status, 200, "{url}");
            assert_eq!(
                response.header("cache-control"),
                Some("public, max-age=31536000, immutable"),
                "{url}"
            );
            assert_eq!(response.header("vary"), Some("Accept-Encoding"), "{url}");
            assert_eq!(
                response.header("x-content-type-options"),
                Some("nosniff"),
                "{url}"
            );
            assert!(response.header("set-cookie").is_none(), "{url}");
            let expected = match url.rsplit('.').next() {
                Some("js") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("svg") => "image/svg+xml",
                Some("png") => "image/png",
                other => panic!("an unexpected file type {other:?}: {url}"),
            };
            assert_eq!(response.header("content-type"), Some(expected), "{url}");
        }
        assert_eq!(plain.header("content-encoding"), None, "{url}");
        if png {
            assert_eq!(gzip.header("content-encoding"), None, "{url}");
            assert_eq!(brotli.header("content-encoding"), None, "{url}");
            assert_eq!(gzip.body, plain.body, "{url}");
            assert_eq!(brotli.body, plain.body, "{url}");
        } else {
            assert_eq!(gzip.header("content-encoding"), Some("gzip"), "{url}");
            assert_eq!(brotli.header("content-encoding"), Some("br"), "{url}");
            assert!(decodes_to(&plain.body, &gzip.body, &brotli.body), "{url}");
        }
    }
}

#[laravel::test]
async fn ac_abuild_13_only_hashed_files_under_assets_are_served() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let html = get(&app, None, "/admin/login").await.text();
    let entry = loaded_urls(&html)
        .into_iter()
        .find(|url| url.contains("/assets/main-") && url.ends_with(".js"))
        .expect("the entry module");

    for path in [
        "/admin/_static/manifest.json".to_owned(),
        "/admin/_static/assets/nope.js".to_owned(),
        "/admin/_static/assets/%2e%2e/manifest.json".to_owned(),
        format!("{entry}.gz"),
    ] {
        let response = get(&app, None, &path).await;
        assert_eq!(response.status, 404, "{path}");
    }
}

#[laravel::test]
async fn ac_abuild_14_without_a_built_bundle_documents_answer_503_and_data_still_works() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let empty = std::env::temp_dir().join(format!("oxleaf-empty-bundle-{}", std::process::id()));
    std::fs::create_dir_all(&empty).expect("a directory");
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .admin_bundle(AdminBundle::from_dir(&empty))
        .build()
        .await;

    for path in ["/admin/login", "/admin/sites/demo-en/panels/pages"] {
        let response = get(&app, Some("ada"), path).await;
        assert_eq!(response.status, 503, "{path}: {}", response.text());
        assert_eq!(
            response.header("content-type"),
            Some("text/plain; charset=utf-8")
        );
        assert!(
            response
                .text()
                .starts_with("The Oxleaf admin bundle is not built."),
            "{}",
            response.text()
        );
    }
    let read = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;
    assert_eq!(read.status, 200, "{}", read.text());
    std::fs::remove_dir_all(&empty).expect("removed");
}

#[laravel::test]
async fn ac_abuild_15_a_guest_is_sent_to_sign_in_with_the_way_back() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let about = id(&app, "leaf.about");

    let response = get(
        &app,
        None,
        &format!("/admin/sites/demo-en/leaves/{about}?tab=seo"),
    )
    .await;

    assert_eq!(response.status, 302, "{}", response.text());
    assert_eq!(
        response.header("location"),
        Some(
            format!(
                "/admin/login?redirect=%2Fadmin%2Fsites%2Fdemo-en%2Fleaves%2F{about}%3Ftab%3Dseo"
            )
            .as_str()
        )
    );
}

#[laravel::test]
async fn ac_abuild_16_every_document_is_the_shell_with_its_status() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let cases = [
        ("bob", "/admin/sites/demo-en/panels/pages".to_owned(), 403),
        ("ada", "/admin/does-not-exist".to_owned(), 404),
        (
            "ada",
            format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.oldPromo")),
            404,
        ),
        (
            "ada",
            "/admin/sites/demo-en/panels/news?page=2".to_owned(),
            200,
        ),
    ];

    for (user, path, status) in cases {
        let response = get(&app, Some(user), &path).await;

        assert_eq!(
            response.status,
            status,
            "{user} {path}: {}",
            response.text()
        );
        assert!(response.text().contains("id=\"oxleaf-admin\""), "{path}");
        assert_eq!(response.header("cache-control"), Some("no-store"), "{path}");
    }
}

#[laravel::test]
async fn ac_abuild_17_content_cannot_end_the_boot_payload() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let path = format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.contact"));
    let before = get(&app, Some("ada"), &path)
        .await
        .text()
        .matches("</script>")
        .count();
    let doc = crate::admin_support::leaf(&app, "leaf.contact", "demo-en").await;
    app.as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id(&app, "leaf.contact"),
                "site": "demo-en",
                "base_version": doc["version"],
                "fields": { "title": "</script><script>alert(1)</script> & co" },
            }),
        )
        .await
        .expect("the update");

    let html = get(&app, Some("ada"), &path).await.text();

    assert_eq!(html.matches("</script>").count(), before);
    assert!(
        html.contains("\\u003c/script\\u003e\\u003cscript\\u003ealert(1)"),
        "{html}"
    );
}

#[laravel::test]
async fn ac_abuild_18_the_admin_version_is_the_bundle_and_schema_hash() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    let document = get(&app, Some("ada"), "/admin/sites/demo-en/panels/pages").await;
    let read = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;

    let version = boot(&document)["admin_version"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let (bundle, schema) = version.split_once('.').expect("two parts");
    let hex = |part: &str| {
        part.len() == 16
            && part
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    };
    assert!(hex(bundle) && hex(schema), "{version}");
    let manifest =
        std::fs::read(root().join("crates/oxleaf/admin-dist/manifest.json")).expect("built");
    let digest = Sha256::digest(&manifest);
    let expected: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(bundle, expected);
    assert_eq!(
        read.header("x-oxleaf-admin-version"),
        Some(version.as_str())
    );
}

#[laravel::test]
async fn ac_abuild_22_the_admin_needs_no_node_and_no_files_of_the_app() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    // SAFETY: nextest runs every test in a process of its own, so no other thread reads the
    // environment while it changes.
    unsafe { std::env::set_var("PATH", "") };
    let app = TestApp::fixture(Fixture::Ux).await;

    let login = get(&app, None, "/admin/login").await;
    let module = loaded_urls(&login.text())
        .into_iter()
        .find(|url| url.contains("/assets/main-") && url.ends_with(".js"))
        .expect("the module script");
    let script = get(&app, None, &module).await;

    assert_eq!(login.status, 200, "{}", login.text());
    assert_eq!(script.status, 200);
}

#[laravel::test]
async fn ac_abuild_28_a_signed_in_user_skips_sign_in() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, Some("ada"), "/admin/login").await;

    assert_eq!(response.status, 302, "{}", response.text());
    assert_eq!(response.header("location"), Some("/admin"));
    assert_eq!(response.header("cache-control"), Some("no-store"));
}

#[laravel::test]
async fn ac_abuild_31_every_document_links_the_three_favicons() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let icons = build_info()["icons"].clone();
    let href = |key: &str| format!("/admin/_static/{}", icons[key].as_str().unwrap_or_default());

    for (user, path) in [
        (Some("ada"), "/admin/account"),
        (None, "/admin/login"),
        (Some("ada"), "/admin/does-not-exist"),
    ] {
        let html = get(&app, user, path).await.text();
        let links = elements(&html, "link");
        let icon_links: Vec<&&str> = links
            .iter()
            .filter(|link| link.contains("rel=\"icon\""))
            .collect();
        assert_eq!(icon_links.len(), 3, "{path}: {links:?}");
        assert!(
            icon_links[0].contains("type=\"image/svg+xml\"")
                && icon_links[0].contains(&format!("href=\"{}\"", href("svg"))),
            "{path}"
        );
        assert!(
            icon_links[1].contains("type=\"image/png\"")
                && icon_links[1].contains("sizes=\"32x32\"")
                && icon_links[1].contains(&format!("href=\"{}\"", href("png32"))),
            "{path}"
        );
        assert!(
            icon_links[2].contains("type=\"image/png\"")
                && icon_links[2].contains("sizes=\"16x16\"")
                && icon_links[2].contains(&format!("href=\"{}\"", href("png16"))),
            "{path}"
        );
        let title = html.find("</title>").expect("a title");
        let first_icon = html.find("rel=\"icon\"").expect("an icon");
        let first_style = html.find("rel=\"stylesheet\"").expect("a stylesheet");
        assert!(
            title < first_icon && html.rfind("rel=\"icon\"").expect("an icon") < first_style,
            "{path}"
        );
        assert!(
            !links
                .iter()
                .any(|link| link.contains("apple-touch-icon") || link.contains("rel=\"manifest\"")),
            "{path}"
        );
    }
}

#[laravel::test]
async fn ac_abuild_32_the_favicons_are_the_brand_files() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let icons = build_info()["icons"].clone();

    for (key, file, content_type) in [
        ("svg", "favicon.svg", "image/svg+xml"),
        ("png32", "favicon-32.png", "image/png"),
        ("png16", "favicon-16.png", "image/png"),
    ] {
        let url = format!("/admin/_static/{}", icons[key].as_str().unwrap_or_default());
        let response = fetch(&app, &url, Some("br, gzip")).await;
        let brand = std::fs::read(root().join("docs/brand").join(file)).expect("a brand file");

        assert_eq!(response.status, 200, "{url}");
        assert_eq!(response.header("content-type"), Some(content_type), "{url}");
        if key == "svg" {
            assert_eq!(response.header("content-encoding"), Some("br"));
            let gzip = fetch(&app, &url, Some("gzip")).await;
            assert!(decodes_to(&brand, &gzip.body, &response.body), "{url}");
        } else {
            assert_eq!(response.header("content-encoding"), None, "{url}");
            assert_eq!(response.body, brand, "{url}");
        }
    }
}

/// The framing and content headers of a shell document or of the 503 text answer.
fn assert_admin_document_headers(response: &TestResponse, what: &str) {
    assert_eq!(
        response.header("x-frame-options"),
        Some("SAMEORIGIN"),
        "{what}"
    );
    assert_eq!(
        response.header("x-content-type-options"),
        Some("nosniff"),
        "{what}"
    );
    let policy = response
        .header("content-security-policy")
        .unwrap_or_default();
    let directives: Vec<&str> = policy
        .split(';')
        .map(str::trim)
        .filter(|directive| !directive.is_empty())
        .collect();
    for directive in [
        "frame-ancestors 'self'",
        "script-src 'self'",
        "object-src 'none'",
        "base-uri 'none'",
    ] {
        assert!(
            directives.contains(&directive),
            "{what}: {directive} is missing from {policy:?}"
        );
    }
}

#[laravel::test]
async fn ac_abuild_33_the_admin_sets_its_own_framing_and_script_policy() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .without_security_headers()
        .build()
        .await;
    let empty = std::env::temp_dir().join(format!(
        "oxleaf-empty-bundle-headers-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&empty).expect("a directory");
    let unbuilt = TestApp::builder()
        .fixture(Fixture::Ux)
        .admin_bundle(AdminBundle::from_dir(&empty))
        .without_security_headers()
        .build()
        .await;

    let login = get(&app, None, "/admin/login").await;
    let account = get(&app, Some("ada"), "/admin/account").await;
    let missing = get(&app, Some("ada"), "/admin/does-not-exist").await;
    let not_built = get(&unbuilt, None, "/admin/login").await;
    let read = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;

    assert_eq!(login.status, 200, "{}", login.text());
    assert_eq!(account.status, 200, "{}", account.text());
    assert_eq!(missing.status, 404, "{}", missing.text());
    assert_eq!(not_built.status, 503, "{}", not_built.text());
    for (what, response) in [
        ("login", &login),
        ("account", &account),
        ("not found", &missing),
        ("not built", &not_built),
    ] {
        assert_admin_document_headers(response, what);
    }
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.header("x-content-type-options"), Some("nosniff"));
    std::fs::remove_dir_all(&empty).expect("removed");
}

//! SEO: the built-in `Seo` field group, the `seo` member of leaf props through `derive_seo`, and
//! the head tags the site handler merges for every page.
//!
//! The head checks render the page with the kit renderer in its head-page mode and read the head
//! through the framework's `assert_head()`. Every test runs on both databases.

use laravel::http::{Response, header};
use laravel::testing::{MakesHttpRequests as _, TestResponse};
use oxleaf::action::ErrorData;
use oxleaf::delivery::{Alternate, PropMap, PropsBuilder, SeoInput, SeoProps, derive_seo};
use oxleaf::testing::{Fixture, PropsJsonRenderer, TestApp};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::publish::{publish_now, update, version};
use crate::render::{assert_cases, asset_id, props, read_vectors, site};
use crate::schemas::delivery_mini;

/// The origin of `demo-en` and `demo-nl` in the kit.
const ORIGIN: &str = "http://localhost:8000";

/// The nine cases of `head.json`.
const HEAD_CASES: [&str; 9] = [
    "title-fallback",
    "meta-title-and-description",
    "whitespace-only-meta-title",
    "no-index",
    "preview",
    "og-image-original",
    "og-image-transform",
    "og-image-relative-url",
    "non-routable",
];

/// A `seo` value with a padded meta title, a description, the hero image and `no_index`.
fn team_seo() -> Value {
    json!({
        "seo": {
            "meta_title": "  Team Oxleaf ",
            "meta_description": "We build a CMS.",
            "og_image": asset_id("asset.heroMountains").to_string(),
            "no_index": true
        }
    })
}

/// `ada` saves the `seo` of `leaf.about` on `demo-en` and publishes it.
async fn publish_team_seo(app: &TestApp) {
    let base = version(app, "leaf.about", "demo-en").await;
    app.as_user("ada")
        .dispatch(update("leaf.about", "demo-en", base, team_seo()))
        .await
        .expect("ada saves the seo of about");
    publish_now(app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada publishes about");
}

/// The JSON form of `asset.heroMountains` as `demo-en` resolves it.
async fn hero(app: &TestApp) -> Value {
    let builder = app.resolve::<PropsBuilder>();
    let site = site(app, "demo-en");
    let assets = app
        .scope(async move || {
            builder
                .asset_refs(&site, &[asset_id("asset.heroMountains")])
                .await
        })
        .await
        .expect("the asset resolves");
    serde_json::to_value(&assets[0]).expect("an asset serializes")
}

/// A URL with the origin of `demo-en` in front when it starts with `/`.
fn absolute(url: &str) -> String {
    if url.starts_with('/') {
        format!("{ORIGIN}{url}")
    } else {
        url.to_owned()
    }
}

/// The UX fixture with the kit renderer in its head-page mode.
async fn head_app() -> TestApp {
    TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "production")
        .renderer(PropsJsonRenderer::new().head_page())
        .build()
        .await
}

/// `GET target` through the framework's request builder, on `APP_URL`'s host (`demo-en`).
async fn framework_get(app: &TestApp, target: &str) -> TestResponse {
    let response = app.app().get(target).await;
    response.assert_status(200);
    response
}

/// The `<link rel="alternate" …>` tags of a body, in order.
fn alternates(body: &str) -> Vec<String> {
    body.match_indices("<link rel=\"alternate\"")
        .map(|(at, _)| {
            let end = body[at..].find('>').expect("a closed tag");
            body[at..=at + end].to_owned()
        })
        .collect()
}

#[laravel::test]
async fn ac_seo_01_schema_describe_has_the_seo_group() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let described = app
        .as_user("ada")
        .read_json("schema_describe", json!({}))
        .await
        .expect("ada reads the schema");

    let groups = described["schema"]["groups"].as_array().expect("groups");
    let seo = groups
        .iter()
        .find(|group| group["handle"] == "seo")
        .expect("a group seo");
    assert_eq!(seo["label"]["en"], "SEO");
    let fields = seo["fields"].as_array().expect("fields");
    let handles: Vec<&str> = fields
        .iter()
        .filter_map(|field| field["handle"].as_str())
        .collect();
    assert_eq!(
        handles,
        ["meta_title", "meta_description", "og_image", "no_index"]
    );
    let (title, description, image, no_index) = (&fields[0], &fields[1], &fields[2], &fields[3]);
    assert_eq!(title["type"], "text", "{title:#}");
    assert_eq!(title["options"]["max"], 60, "{title:#}");
    assert_ne!(title["options"]["multiline"], true, "{title:#}");
    assert_eq!(title["label"]["en"], "Meta title");
    assert_eq!(description["type"], "text", "{description:#}");
    assert_eq!(description["options"]["multiline"], true, "{description:#}");
    assert_eq!(description["options"]["max"], 160, "{description:#}");
    assert_eq!(image["type"], "asset", "{image:#}");
    assert_eq!(image["options"]["accept"], json!(["image"]), "{image:#}");
    assert_eq!(image["options"]["multiple"], false, "{image:#}");
    assert_eq!(
        image["label"],
        json!({ "en": "OG image", "nl": "Deelafbeelding" })
    );
    assert_eq!(no_index["type"], "boolean", "{no_index:#}");
    assert_eq!(no_index["default"], false, "{no_index:#}");
    assert_eq!(
        no_index["label"],
        json!({ "en": "Hide from search engines", "nl": "Verbergen voor zoekmachines" })
    );
}

#[laravel::test]
async fn ac_seo_02_a_meta_title_longer_than_60_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = version(&app, "leaf.about", "demo-en").await;

    let error: Error = app
        .as_user("ada")
        .dispatch(update(
            "leaf.about",
            "demo-en",
            base,
            json!({ "seo": { "meta_title": "a".repeat(61), "meta_description": "",
                             "og_image": null, "no_index": false } }),
        ))
        .await
        .expect_err("the save is refused");

    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    let ErrorData::ValidationFailed { problems } = &error.data else {
        panic!("no problems: {:?}", error.data);
    };
    let problems: Vec<Value> = problems
        .iter()
        .map(|problem| serde_json::to_value(problem).expect("a problem serializes"))
        .collect();
    assert!(
        problems.iter().any(|problem| {
            problem["tier"] == "save"
                && problem["key"] == "validation.maxLength"
                && problem["args"]["max"] == 60
                && problem["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with("meta_title"))
        }),
        "{problems:#?}"
    );
}

#[laravel::test]
async fn ac_seo_03_seo_falls_back_to_the_leaf() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "production")
        .build()
        .await;

    let hello = props(&app, "leaf.helloOxleaf", "demo-en").await;
    let about = props(&app, "leaf.about", "demo-en").await;
    let product = props(&app, "leaf.catProduct", "demo-en").await;

    assert_eq!(
        hello["seo"],
        json!({ "title": "Hello Oxleaf", "description": null,
                "canonical": format!("{ORIGIN}/news/hello-oxleaf"), "robots": null, "og_image": null })
    );
    assert_eq!(about["seo"]["title"], "About us");
    assert_eq!(product["seo"]["title"], "Product");
}

#[laravel::test]
async fn ac_seo_04_seo_takes_the_trimmed_meta_values_and_the_og_image() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "production")
        .build()
        .await;
    publish_team_seo(&app).await;

    let about = props(&app, "leaf.about", "demo-en").await;
    let asset = hero(&app).await;

    let seo = &about["seo"];
    assert_eq!(seo["title"], "Team Oxleaf");
    assert_eq!(seo["description"], "We build a CMS.");
    assert_eq!(seo["robots"], "noindex");
    let url = seo["og_image"]["url"].as_str().expect("an og image url");
    assert_eq!(url, absolute(asset["url"].as_str().expect("an asset url")));
    assert!(url.starts_with("http"), "{url}");
    assert_eq!(seo["og_image"]["width"], 2400);
    assert_eq!(seo["og_image"]["height"], 1600);
    assert_eq!(seo["og_image"]["alt"], "Snowy mountains at sunrise");
}

#[laravel::test]
async fn ac_seo_05_the_og_image_transform_gives_the_transform() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .delivery(|delivery| {
            delivery.og_image_transform("wide");
        })
        .build()
        .await;
    publish_team_seo(&app).await;

    let about = props(&app, "leaf.about", "demo-en").await;
    let asset = hero(&app).await;

    let og = &about["seo"]["og_image"];
    assert_eq!(og["width"], 1200);
    assert_eq!(og["height"], 500);
    let wide = asset["transforms"]["wide"]["src"]
        .as_str()
        .expect("a wide transform");
    assert_eq!(og["url"], absolute(wide));
    assert_ne!(og["url"], absolute(asset["url"].as_str().expect("a url")));
}

#[laravel::test]
async fn ac_seo_06_a_page_head_has_the_seo_tags_and_hreflang_links() {
    let app = head_app().await;

    let response = framework_get(&app, "/about").await;

    let about = format!("{ORIGIN}/about");
    response
        .assert_head()
        .title("About us")
        .link("canonical", &about)
        .meta("og:title", "About us")
        .meta("og:type", "website")
        .meta("og:url", &about)
        .meta("twitter:card", "summary")
        .missing("description")
        .missing("robots");
    assert_eq!(
        alternates(&response.text()),
        [
            format!("<link rel=\"alternate\" href=\"{about}\" hreflang=\"en\">"),
            format!("<link rel=\"alternate\" href=\"{ORIGIN}/nl/over-ons\" hreflang=\"nl\">"),
            format!("<link rel=\"alternate\" href=\"{about}\" hreflang=\"x-default\">"),
        ]
    );
}

#[laravel::test]
async fn ac_seo_07_one_alternate_or_a_preview_gives_no_hreflang() {
    let app = head_app().await;

    let team = framework_get(&app, "/about/team").await;
    let link = app
        .as_user("ada")
        .read_json(
            "preview_url",
            json!({ "leaf": crate::render::id("leaf.about"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads the preview URL");
    let url = link["url"].as_str().expect("a url");
    let target = url.strip_prefix(ORIGIN).expect("on demo-en");
    let preview = framework_get(&app, target).await;

    team.assert_head().missing("alternate");
    assert!(alternates(&team.text()).is_empty(), "{}", team.text());
    preview
        .assert_head()
        .meta("robots", "noindex")
        .missing("alternate");
    assert!(alternates(&preview.text()).is_empty(), "{}", preview.text());
}

#[test]
fn ac_seo_08_derive_seo_gives_every_case_of_the_shared_vectors() {
    let cases = read_vectors("head.json");
    let names: Vec<&str> = cases
        .iter()
        .filter_map(|case| case["name"].as_str())
        .collect();
    assert_eq!(names, HEAD_CASES);
    assert_cases(&cases, &HEAD_CASES);

    for case in &cases {
        let input = &case["input"];
        let canonical = input["canonical"].as_str();
        let seo: Option<PropMap> = match &input["seo"] {
            Value::Null => None,
            value => Some(serde_json::from_value(value.clone()).expect("a seo map")),
        };
        let site_origin = canonical.map(origin_of).unwrap_or_default();
        let derived = derive_seo(SeoInput {
            title: input["title"].as_str().expect("a title"),
            canonical,
            preview: input["preview"].as_bool().expect("a preview flag"),
            seo: seo.as_ref(),
            og_image_transform: input["og_image_transform"].as_str(),
            site_origin: &site_origin,
        });

        assert_eq!(
            serde_json::to_value(&derived).expect("seo serializes"),
            case["seo"],
            "case {}",
            case["name"]
        );
    }
}

/// The origin of an absolute URL: its scheme and authority.
fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").expect("an absolute URL");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{scheme}://{authority}")
}

#[laravel::test]
async fn ac_seo_10_the_head_of_a_page_with_seo_values() {
    let app = head_app().await;
    publish_team_seo(&app).await;
    let asset = hero(&app).await;
    let image = absolute(asset["url"].as_str().expect("an asset url"));

    let response = framework_get(&app, "/about").await;

    response
        .assert_head()
        .title("Team Oxleaf")
        .meta("description", "We build a CMS.")
        .meta("og:description", "We build a CMS.")
        .meta("twitter:description", "We build a CMS.")
        .meta("robots", "noindex")
        .meta("og:image", &image)
        .meta("twitter:image", &image)
        .meta("og:image:width", "2400")
        .meta("og:image:height", "1600")
        .meta("og:image:alt", "Snowy mountains at sunrise")
        .meta("twitter:card", "summary_large_image")
        .missing("alternate");
    assert!(
        alternates(&response.text()).is_empty(),
        "{}",
        response.text()
    );
}

/// The handler of `GET /head-check`: the head of fixed SEO values and three alternates, two with the locale `en`.
async fn head_check() -> laravel::Result<Response> {
    let seo = SeoProps {
        title: "T".to_owned(),
        description: None,
        canonical: Some("http://mini.localhost/t".to_owned()),
        robots: None,
        og_image: None,
    };
    let alternate = |site: &str, locale: &str, url: &str| Alternate {
        site: site.to_owned(),
        name: site.to_owned(),
        locale: locale.to_owned(),
        url: url.to_owned(),
        current: false,
    };
    let alternates = [
        alternate("a", "en", "http://a.test/x"),
        alternate("b", "en", "http://b.test/x"),
        alternate("c", "nl", "http://c.test/x"),
    ];
    laravel::head::merge(seo.head(&alternates));
    let head = laravel::head::render()?;
    Ok(Response::new(format!(
        "<!DOCTYPE html><html><head>{}</head><body></body></html>",
        head.as_str()
    ))
    .with_header(header::CONTENT_TYPE, "text/html; charset=utf-8"))
}

#[laravel::test]
async fn ac_seo_11_hreflang_skips_a_repeated_locale_and_adds_x_default() {
    let app = delivery_mini::builder()
        .routing(|routing| {
            routing.routes(|router| {
                router.get("/head-check", head_check);
            });
        })
        .build()
        .await;
    delivery_mini::content(&app).await;

    let response = framework_get(&app, "/head-check").await;

    let body = response.text();
    assert_eq!(
        alternates(&body),
        [
            "<link rel=\"alternate\" href=\"http://a.test/x\" hreflang=\"en\">",
            "<link rel=\"alternate\" href=\"http://c.test/x\" hreflang=\"nl\">",
            "<link rel=\"alternate\" href=\"http://a.test/x\" hreflang=\"x-default\">",
        ]
    );
    assert!(!body.contains("http://b.test/x"), "{body}");
    response
        .assert_head()
        .meta("twitter:card", "summary")
        .missing("og:image");
}

#[cfg(feature = "minijinja")]
#[laravel::test]
async fn ac_seo_09_a_minijinja_layout_renders_the_head_with_head() {
    let app = delivery_mini::with_renderer(oxleaf::render::minijinja::renderer())
        .env("APP_ENV", "production")
        .views(&crate::mj::MINI_TEMPLATES)
        .views(&[(
            "page.html",
            "<!DOCTYPE html><html><head>{{ head() }}</head><body></body></html>",
        )])
        .build()
        .await;
    delivery_mini::content(&app).await;

    let response = app.app().get("/hello").await;

    response.assert_status(200);
    let hello = format!("{}/hello", delivery_mini::ORIGIN);
    response
        .assert_head()
        .title("Hello")
        .link("canonical", &hello)
        .meta("og:title", "Hello")
        .meta("og:type", "website")
        .meta("og:url", &hello)
        .meta("twitter:card", "summary")
        .missing("description")
        .missing("robots")
        .missing("alternate");
    assert_eq!(
        response.text().matches("<title").count(),
        1,
        "{}",
        response.text()
    );
}

//! MJ: the minijinja adapter and its helpers, on `DeliveryMini` with the mini templates and on the
//! UX fixture with view files of the test's own. Every request test runs on both databases.

use oxleaf::Error;
use oxleaf::delivery::{
    BoxFuture, LeafProps, PreviewMode, PropsContext, PropsExtension, Renderer as _,
};
use oxleaf::render::minijinja;
use oxleaf::testing::{Fixture, HtmlPage, TestApp, TestAppBuilder, TestResponse};
use serde_json::{Map, Value, json};

use crate::schemas::delivery_mini::{self, FirstExtension, SecondExtension};
use crate::schemas::routing;

/// The mini templates: the view files of `DeliveryMini`, without a trailing line break.
pub(crate) const MINI_TEMPLATES: [(&str, &str); 5] = [
    (
        "page.html",
        "<h1>{{ leaf.title }}</h1>{{ fields.intro|oxleaf_richtext }}{{ oxleaf_blocks(fields.blocks) }}",
    ),
    ("Special/Landing.html", "<h1>{{ leaf.title }}</h1>"),
    (
        "blocks/quote.html",
        "<blockquote {{ attrs }}>{{ block.quote }}</blockquote>",
    ),
    (
        "blocks/text.html",
        "<div {{ attrs }}>{{ block.body|oxleaf_richtext }}</div>",
    ),
    (
        "not-found.html",
        "404 {{ site.handle }} {{ layout.menu.fields.items|length }}",
    ),
];

/// The mini templates without the file at `left_out`.
fn mini_templates_without(left_out: &str) -> Vec<(&'static str, &'static str)> {
    MINI_TEMPLATES
        .into_iter()
        .filter(|(path, _)| *path != left_out)
        .collect()
}

/// `DeliveryMini` with the minijinja adapter and the mini templates, `page.html` replaced when
/// `page` is given.
fn mini(page: Option<&str>) -> TestAppBuilder {
    let builder = delivery_mini::with_renderer(minijinja::renderer()).views(&MINI_TEMPLATES);
    match page {
        Some(page) => builder.views(&[("page.html", page)]),
        None => builder,
    }
}

/// "Given the schema `DeliveryMini` with its seed and the minijinja adapter with the mini
/// templates".
async fn mini_app(page: Option<&str>) -> TestApp {
    let app = mini(page).build().await;
    delivery_mini::content(&app).await;
    app
}

async fn get(app: &TestApp, site: &str, path: &str) -> TestResponse {
    app.request("GET", path).site(site).send().await
}

/// The UX fixture with the minijinja adapter, `page.html` as given and every other page view
/// empty.
async fn ux_with_page(page: &str) -> TestApp {
    TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(minijinja::renderer())
        .views(&[
            ("page.html", page),
            ("article.html", ""),
            ("category.html", ""),
            ("not-found.html", ""),
        ])
        .build()
        .await
}

/// `asset.heroMountains` as `demo-en` resolves it in leaf props.
async fn hero_mountains(app: &TestApp) -> Value {
    let id = app.id("asset.heroMountains").to_string();
    let refs = app
        .as_user("ada")
        .read_json("refs_resolve", json!({ "site": "demo-en", "assets": [id] }))
        .await
        .expect("ada resolves the asset");
    refs["assets"][&id].clone()
}

#[laravel::test]
async fn ac_mj_01_a_page_renders_its_title_rich_text_and_blocks() {
    let app = mini_app(None).await;

    let response = get(&app, "mini-en", "/hello").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        response.text(),
        format!(
            "<h1>Hello</h1><p>Hi <strong>there</strong></p><blockquote data-oxleaf-uid=\"{}\" \
             data-oxleaf-block=\"quote\">Fast &amp; simple</blockquote><div data-oxleaf-uid=\"{}\" \
             data-oxleaf-block=\"text\"><p>Body text</p></div>",
            delivery_mini::uid(1),
            delivery_mini::uid(2)
        )
    );
}

#[laravel::test]
async fn ac_mj_02_a_page_gets_the_members_of_the_props_as_variables() {
    let app = mini(Some(
        "{{ site.locale }}|{{ leaf.path }}|{{ layout.menu.fields.items|length }}|{{ data.answer }}|\
         {{ preview is none }}|{{ fields.cta.href }}",
    ))
    .delivery(|delivery| {
        delivery
            .extend("page", FirstExtension)
            .extend("page", SecondExtension);
    })
    .build()
    .await;
    delivery_mini::content(&app).await;

    let response = get(&app, "mini-en", "/hello").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.text(), "en|/hello|2|42|true|https://example.com");
}

#[test]
fn ac_mj_03_page_names_are_handles_and_declared_paths_with_dots() {
    let renderer = minijinja::renderer();

    assert_eq!(renderer.page_name("article", None), "article");
    assert_eq!(renderer.page_name("landing-page", None), "landing-page");
    assert_eq!(
        renderer.page_name("article", Some("blog/post")),
        "blog.post"
    );
    assert_eq!(renderer.name(), "minijinja");
    assert_eq!(renderer.preview_mode(), PreviewMode::AutosaveReload);
}

#[laravel::test]
async fn ac_mj_04_a_missing_page_view_stops_the_boot() {
    let without_landing = delivery_mini::with_renderer(minijinja::renderer())
        .views(&mini_templates_without("Special/Landing.html"))
        .try_build()
        .await;
    let gone = mini(None)
        .delivery(|delivery| {
            delivery.not_found_page("gone");
        })
        .try_build()
        .await;

    let Err(failure) = without_landing else {
        panic!("an app without the view Special.Landing booted");
    };
    assert!(
        failure.message.contains(
            "oxleaf: template \"Special.Landing\" not found (content type \"landing-page\")"
        ),
        "{}",
        failure.message
    );
    let Err(failure) = gone else {
        panic!("an app without the view gone booted");
    };
    assert!(
        failure
            .message
            .contains("oxleaf: template \"gone\" not found (not-found page)"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_mj_05_a_missing_block_view_fails_only_the_page_that_has_the_block() {
    let app = delivery_mini::with_renderer(minijinja::renderer())
        .views(&mini_templates_without("blocks/quote.html"))
        .build()
        .await;
    delivery_mini::content(&app).await;

    let hello = get(&app, "mini-en", "/hello").await;
    let home = get(&app, "mini-en", "/").await;

    assert_eq!(hello.status, 500, "{}", hello.text());
    assert_eq!(home.status, 200, "{}", home.text());
}

#[laravel::test]
async fn ac_mj_06_every_helper_gives_the_empty_string_for_none() {
    let app = mini_app(Some(
        "[{{ none|oxleaf_richtext }}][{{ oxleaf_image(none) }}][{{ oxleaf_image_url(none) }}]\
         [{{ oxleaf_link_attrs(none) }}][{{ oxleaf_blocks(none) }}]",
    ))
    .await;

    let response = get(&app, "mini-en", "/").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.text(), "[][][][][]");
}

#[laravel::test]
async fn ac_mj_07_link_attributes_open_a_new_tab() {
    let app = mini_app(Some("<a {{ oxleaf_link_attrs(fields.cta) }}>x</a>")).await;

    let response = get(&app, "mini-en", "/hello").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.text(),
        "<a href=\"https://example.com\" target=\"_blank\" rel=\"noopener noreferrer\">x</a>"
    );
}

#[laravel::test]
async fn ac_mj_08_the_not_found_page_renders_with_the_site_and_the_layout() {
    let app = mini(None)
        .delivery(|delivery| {
            delivery.not_found_page("not-found");
        })
        .build()
        .await;
    delivery_mini::content(&app).await;

    let response = get(&app, "mini-en", "/nope").await;

    assert_eq!(response.status, 404, "{}", response.text());
    assert_eq!(response.text(), "404 mini-en 2");
}

#[laravel::test]
async fn ac_mj_09_an_image_with_a_transform_and_its_urls() {
    let app = ux_with_page(
        "{{ oxleaf_image(fields.blocks[0].image, transform=\"card\", sizes=\"100vw\", class=\"hero\") }}\
         |{{ oxleaf_image_url(fields.blocks[0].image, \"card\") }}|{{ oxleaf_image_url(fields.blocks[0].image) }}",
    )
    .await;
    let asset = hero_mountains(&app).await;
    let card = &asset["transforms"]["card"];
    let sources = card["sources"].as_array().expect("the card's sources");

    let response = get(&app, "demo-en", "/about").await;

    assert_eq!(response.status, 200, "{}", response.text());
    let text = response.text();
    let mut parts = text.rsplitn(3, '|');
    let original = parts.next().expect("the original URL");
    let transformed = parts.next().expect("the transform URL");
    let markup = parts.next().expect("the markup");
    assert_eq!(transformed, card["src"].as_str().expect("a src"));
    assert_eq!(original, asset["url"].as_str().expect("a url"));
    let page = HtmlPage::parse(markup);
    let images = page.all("img");
    assert_eq!(images.len(), 1, "{markup}");
    let img = images[0];
    assert_eq!(img.attr("src"), card["src"].as_str(), "{markup}");
    assert_eq!(
        img.attr("srcset"),
        sources.last().and_then(|source| source["srcset"].as_str()),
        "{markup}"
    );
    assert_eq!(img.attr("sizes"), Some("100vw"), "{markup}");
    assert_eq!(img.attr("width"), Some("600"), "{markup}");
    assert_eq!(img.attr("height"), Some("400"), "{markup}");
    assert_eq!(
        img.attr("alt"),
        Some("Snowy mountains at sunrise"),
        "{markup}"
    );
    assert_eq!(img.attr("class"), Some("hero"), "{markup}");
    assert_eq!(img.attr("loading"), Some("lazy"), "{markup}");
    let pictures = page.all("picture");
    let wrapped = sources.len() > 1;
    assert_eq!(pictures.len(), usize::from(wrapped), "{markup}");
    if wrapped {
        let inside = page.inside(pictures[0]);
        let types: Vec<&str> = inside
            .iter()
            .filter(|element| element.tag == "source")
            .map(|source| source.attr("type").expect("a type"))
            .collect();
        let expected: Vec<&str> = sources[..sources.len() - 1]
            .iter()
            .map(|source| source["type"].as_str().expect("a type"))
            .collect();
        assert_eq!(types, expected, "{markup}");
        assert!(
            inside.iter().any(|element| element.tag == "img"),
            "{markup}"
        );
    }
}

#[laravel::test]
async fn ac_mj_10_an_unknown_transform_gives_the_original() {
    let app =
        ux_with_page("{{ oxleaf_image(fields.blocks[0].image, transform=\"no-such\") }}").await;
    let asset = hero_mountains(&app).await;

    let response = get(&app, "demo-en", "/about").await;

    assert_eq!(response.status, 200, "{}", response.text());
    let text = response.text();
    let page = HtmlPage::parse(&text);
    let images = page.all("img");
    assert_eq!(images.len(), 1, "{text}");
    assert_eq!(images[0].attr("src"), asset["url"].as_str(), "{text}");
    assert_eq!(images[0].attr("width"), Some("2400"), "{text}");
    assert_eq!(images[0].attr("height"), Some("1600"), "{text}");
    assert_eq!(images[0].attr("srcset"), None, "{text}");
    assert!(page.all("picture").is_empty(), "{text}");
}

#[laravel::test]
async fn a_block_view_sees_the_page_variables_and_the_filter_takes_an_image_transform() {
    let app = mini(Some(
        "{{ oxleaf_blocks(fields.blocks) }}|{{ fields.intro|oxleaf_richtext(image_transform=\"card\") }}",
    ))
    .views(&[(
        "blocks/quote.html",
        "<q {{ oxleaf_block_attrs(block) }}>{{ leaf.title }}:{{ block.quote }}</q>",
    )])
    .build()
    .await;
    delivery_mini::content(&app).await;

    let response = get(&app, "mini-en", "/hello").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.text(),
        format!(
            "<q data-oxleaf-uid=\"{}\" data-oxleaf-block=\"quote\">Hello:Fast &amp; simple</q>\
             <div data-oxleaf-uid=\"{}\" data-oxleaf-block=\"text\"><p>Body text</p></div>|\
             <p>Hi <strong>there</strong></p>",
            delivery_mini::uid(1),
            delivery_mini::uid(2)
        )
    );
}

/// `data` that never passed `resolve`: a document with a script link, a size that is not a number
/// and 40 nested blockquotes, and a link with a script `href`.
struct UnresolvedExtension;

impl PropsExtension for UnresolvedExtension {
    fn extend<'a>(
        &'a self,
        _cx: &'a PropsContext<'a>,
        _props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        let mut nested =
            json!({ "type": "paragraph", "content": [{ "type": "text", "text": "deep" }] });
        for _ in 0..40 {
            nested = json!({ "type": "blockquote", "content": [nested] });
        }
        let data = json!({
            "doc": {
                "type": "doc",
                "content": [
                    { "type": "paragraph", "content": [{
                        "type": "text",
                        "text": "click",
                        "marks": [{
                            "type": "link",
                            "attrs": { "href": "javascript:alert(1)", "new_tab": true }
                        }]
                    }] },
                    { "type": "image", "attrs": { "asset": {
                        "url": "/a.png", "alt": "", "width": "1\" onerror=\"alert(1)", "height": 10
                    } } },
                    nested
                ]
            },
            "link": { "href": " javascript:alert(1)" }
        });
        Box::pin(async move {
            let Value::Object(data) = data else {
                unreachable!("an object literal")
            };
            Ok(data)
        })
    }
}

#[laravel::test]
async fn ac_mj_15_the_markup_helpers_stay_safe_for_data_that_never_passed_resolve() {
    let app = mini(Some(
        "{{ data.doc|oxleaf_richtext }}<a {{ oxleaf_link_attrs(data.link) }}>x</a>",
    ))
    .delivery(|delivery| {
        delivery.extend("page", UnresolvedExtension);
    })
    .build()
    .await;
    delivery_mini::content(&app).await;

    let response = get(&app, "mini-en", "/hello").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.text(),
        format!(
            "<p>click</p><img src=\"/a.png\" height=\"10\" alt=\"\" loading=\"lazy\">{}{}<a >x</a>",
            "<blockquote>".repeat(32),
            "</blockquote>".repeat(32)
        )
    );
}

#[laravel::test]
async fn ac_mj_16_a_template_error_reaches_the_framework_with_its_file_and_line() {
    // `{{ leaf.title }` does not close its expression: a syntax error on line 2.
    const BROKEN: &str = "<h1>\n{{ leaf.title }</h1>";
    for debug in ["true", "false"] {
        let reports = crate::action::Reports::default();
        let app = mini(Some(BROKEN))
            .env("APP_DEBUG", debug)
            .errors(reports.record())
            .build()
            .await;
        delivery_mini::content(&app).await;
        reports.take();

        let response = get(&app, "mini-en", "/hello").await;

        assert_eq!(response.status, 500, "{}", response.text());
        let reported = reports.take();
        assert_eq!(reported.len(), 1, "{reported:?}");
        assert!(reported[0].contains("page.html:2"), "{reported:?}");
        assert!(!reported[0].contains("Internal error."), "{reported:?}");
        assert_eq!(
            response.text().contains("page.html"),
            debug == "true",
            "debug {debug}: {}",
            response.text()
        );
    }
}

#[laravel::test]
async fn ac_mj_17_views_link_to_routes_and_see_the_route() {
    let app = routing::without_routes()
        .renderer(minijinja::renderer())
        .delivery(routing::register)
        .views(&[
            (
                "product.html",
                "{{ oxleaf_route(leaf, 'quote') }}|{{ oxleaf_route(leaf, 'gallery', number=2) }}|\
                 {{ oxleaf_route(leaf, 'nothing') }}|{{ oxleaf_route(none, 'quote') }}",
            ),
            ("ProductQuote.html", "{{ route.name }} {{ route.href }}"),
            ("page.html", ""),
            ("listing.html", ""),
        ])
        .build()
        .await;
    routing::content(&app).await;

    let english = get(&app, "shop-en", "/chair").await;
    let dutch = get(&app, "shop-nl", "/stoel").await;
    let quote = get(&app, "shop-nl", "/stoel/offerte").await;

    assert_eq!(english.status, 200, "{}", english.text());
    assert_eq!(english.text(), "/chair/quote|/chair/photos/2||");
    assert_eq!(dutch.text(), "/nl/stoel/offerte|/nl/stoel/photos/2||");
    assert_eq!(quote.text(), "quote /nl/stoel/offerte");
}

#[laravel::test]
async fn ac_mj_18_a_published_leaf_can_render_the_not_found_view() {
    let app = mini(Some(
        "{{ head() }}<h1>{{ fields.title }}</h1>{{ layout.menu.fields.items|length }}",
    ))
    .env("APP_ENV", "production")
    .delivery(|delivery| {
        delivery
            .not_found_page("not-found")
            .not_found_leaf("mini-en", "/hello");
    })
    .build()
    .await;
    delivery_mini::content(&app).await;
    let response = get(&app, "mini-en", "/unknown").await;
    assert_eq!(response.status, 404, "{}", response.text());
    let body = response.text();
    assert!(body.contains("<h1>Hello</h1>2"), "{body}");
    assert!(body.contains("noindex") && body.contains("Hello"), "{body}");
    let other = get(&app, "mini-nl", "/unknown").await;
    assert_eq!(other.status, 404);
    assert_eq!(other.text(), "404 mini-nl 2");
}

/// `data.players`: the embed values of the shared vectors; `data.poster`: one with a poster.
struct EmbedExtension;

impl PropsExtension for EmbedExtension {
    fn extend<'a>(
        &'a self,
        _cx: &'a PropsContext<'a>,
        _props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        Box::pin(async move {
            let embeds: Vec<Value> = crate::render::read_vectors("embeds.json")
                .into_iter()
                .map(|case| case["embed"].clone())
                .collect();
            let mut poster = embeds[0].clone();
            poster["title"] = json!("Launch \"day\"");
            poster["poster"] = json!({
                "kind": "image", "url": "/o.jpg", "width": 1280, "height": 720, "alt": "A stage",
                "transforms": { "card": { "src": "/c.jpg", "width": 600, "height": 338,
                    "sources": [{ "type": "image/jpeg", "srcset": "/c.jpg 600w" }] } }
            });
            let mut captioned = poster.clone();
            captioned["caption"] = json!("On <stage>");
            Ok(Map::from_iter([
                ("players".to_owned(), Value::Array(embeds)),
                ("poster".to_owned(), poster),
                ("captioned".to_owned(), captioned),
            ]))
        })
    }
}

/// A request for `/hello` on `mini-en` with [`EmbedExtension`] and `page` as `page.html`.
async fn embed_page(page: &str) -> String {
    let app = mini(Some(page))
        .delivery(|delivery| {
            delivery.extend("page", EmbedExtension);
        })
        .build()
        .await;
    delivery_mini::content(&app).await;
    let response = get(&app, "mini-en", "/hello").await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.text().to_owned()
}

/// The `srcdoc` of the one frame in `html`, unescaped, and `html` with `src` in its place.
fn frame_document(html: &str, src: &str) -> (String, String) {
    let (before, rest) = html.split_once(" srcdoc=\"").expect("a srcdoc");
    let (document, after) = rest.split_once('"').expect("a closed srcdoc");
    let document = document
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let src = src.replace('&', "&amp;");
    (document, format!("{before} src=\"{src}\"{after}"))
}

#[laravel::test]
async fn ac_mj_19_the_embed_helper_agrees_with_the_shared_players() {
    let html =
        embed_page("{% for embed in data.players %}{{ oxleaf_embed(embed) }}\n{% endfor %}").await;

    let cases = crate::render::read_vectors("embeds.json");
    let players: Vec<&str> = html.split('\n').collect();
    assert_eq!(players.len(), cases.len() + 1, "{html}");
    for (case, player) in cases.iter().zip(players) {
        let name = &case["name"];
        if case["player"].is_null() {
            assert_eq!(player, "", "{name}");
            continue;
        }
        let src = case["player"]["src"].as_str().expect("a src");
        let (document, loaded) = frame_document(player, src);
        assert_eq!(json!(loaded), case["player"]["html"], "{name}");
        // The document is nothing but a link to the player.
        assert_eq!(
            document.matches("https://").count(),
            1,
            "{name}: {document}"
        );
        assert!(
            document.contains(&format!(
                "<a href=\"{}\" referrerpolicy=\"strict-origin-when-cross-origin\">",
                src.replace('&', "&amp;")
            )),
            "{name}: {document}"
        );
        assert!(!document.contains("<script"), "{name}: {document}");
    }
}

#[laravel::test]
async fn ac_mj_20_the_embed_helper_shows_the_poster_and_the_title_in_its_frame() {
    let html = embed_page(
        "{{ oxleaf_embed(data.poster, transform=\"card\", sizes=\"50vw\", class=\"wide\") }}",
    )
    .await;

    assert!(
        html.starts_with("<div class=\"wide\" data-oxleaf-embed=\"youtube\""),
        "{html}"
    );
    let (document, _) = frame_document(&html, "");
    assert!(
        document.contains(
            "<img src=\"/c.jpg\" srcset=\"/c.jpg 600w\" sizes=\"50vw\" width=\"600\" \
             height=\"338\" alt=\"\" loading=\"lazy\"><svg "
        ),
        "{document}"
    );
    assert!(
        document.contains("svg{position:absolute;inset:0;margin:auto}"),
        "{document}"
    );
    assert!(
        document.ends_with("</svg><span>Launch &quot;day&quot;</span></a>"),
        "{document}"
    );
}

#[laravel::test]
async fn ac_mj_22_a_video_in_rich_text_is_the_player_with_its_caption() {
    let doc = "{% set doc = {'type': 'doc', 'content': [\
        {'type': 'embed', 'attrs': {'embed': data.poster}},\
        {'type': 'embed', 'attrs': {'embed': data.captioned}},\
        {'type': 'embed', 'attrs': {'embed': {'provider': 'x'}}}]} %}";
    let player = "{{ oxleaf_embed(data.poster, transform=\"card\") }}";
    let expected = embed_page(player).await;
    let html = embed_page(&format!(
        "{doc}{{{{ doc|oxleaf_richtext(image_transform=\"card\") }}}}"
    ))
    .await;
    let asked = embed_page(&format!(
        "{doc}{{{{ doc|oxleaf_richtext(consent_url=\"/cookies\") }}}}"
    ))
    .await;

    assert_eq!(
        html,
        format!("{expected}<figure>{expected}<figcaption>On &lt;stage&gt;</figcaption></figure>")
    );
    assert!(!asked.contains("youtube-nocookie"), "{asked}");
    assert_eq!(asked.matches("/cookies").count(), 2, "{asked}");
}

#[laravel::test]
async fn ac_mj_21_a_consent_url_takes_the_place_of_the_player() {
    let asked =
        embed_page("{{ oxleaf_embed(data.poster, consent_url=\"/cookies?for=video\") }}").await;
    let refused =
        embed_page("{{ oxleaf_embed(data.poster, consent_url=\"javascript:alert(1)\") }}").await;
    let given = embed_page("{{ oxleaf_embed(data.poster, consent_url=none) }}").await;

    for html in [&asked, &refused] {
        assert!(!html.contains("youtube-nocookie"), "{html}");
        assert!(!html.contains("javascript"), "{html}");
    }
    let (document, _) = frame_document(&asked, "");
    assert!(
        document.contains("<a href=\"/cookies?for=video\" target=\"_top\">"),
        "{document}"
    );
    assert!(
        given.contains("https://www.youtube-nocookie.com/embed/"),
        "{given}"
    );
}

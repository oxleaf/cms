//! Video metadata, the restricted provider client and poster imports. Every provider
//! request is answered in-process, including DNS and the image bytes.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::http::{Next, Request, Response, client, header, middleware};
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{
    Fixture, PropsJsonRenderer, TestApp, TestAppBuilder, TestResponse, with_embed_dns,
};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::admin_support::post;
use crate::assets_support::{file, uploads};
use crate::schemas::{asset_lab, media};

pub(crate) const YOUTUBE: &str = "https://youtu.be/dQw4w9WgXcQ?t=1m30s";
const VIMEO: &str = "https://player.vimeo.com/video/76979871?h=8272103f6e#t=45s";
const YT_INFO: &str = "https://www.youtube.com/oembed*";
const VM_INFO: &str = "https://vimeo.com/api/oembed.json*";
const MAX: &str = "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg";
const HQ: &str = "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg";
const THUMBNAIL: &str = "https://i.vimeocdn.com/video/photo_960.jpg?signature=test";

fn public() -> Vec<IpAddr> {
    vec![IpAddr::from([93, 184, 216, 34])]
}

pub(crate) async fn offline<T>(work: impl Future<Output = T>) -> T {
    with_embed_dns(|_| async { public() }, work).await
}

async fn lab() -> TestApp {
    asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<media::Episode>();
    })
    .build()
    .await
}

fn reply() -> Value {
    json!({
        "type": "video", "title": "  A launch  ", "width": 1920, "height": 1080,
        "html": "<script>doNotStore()</script>", "thumbnail_url": "https://ignored.example/poster.jpg"
    })
}

pub(crate) async fn provider(app: &TestApp) -> client::HttpFake {
    app.scope(async || {
        client::fake()
            .with(YT_INFO, reply())
            .with(
                VM_INFO,
                json!({
                    "type": "video", "title": "Teaser", "width": 800, "height": 600, "duration": 61,
                    "thumbnail_url": THUMBNAIL, "html": "<script>doNotStore()</script>"
                }),
            )
            .with(MAX, client::response().body(file("quad.jpg")))
            .with(THUMBNAIL, client::response().body(file("quad.png")))
            .prevent_stray_requests()
    })
    .await
}

async fn resolve(app: &TestApp, url: &str) -> Result<Value, Box<Error>> {
    app.as_user("uma")
        .read_json("embed_resolve", json!({"url": url}))
        .await
        .map_err(Box::new)
}

async fn create(app: &TestApp, video: Value) -> Result<Value, Box<Error>> {
    app.as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en", "content_type": "episode", "fields": {"title": "Episode", "video": video}
            }),
        )
        .await
        .map_err(Box::new)
}

async fn draft(app: &TestApp, leaf: &Value) -> Value {
    app.as_user("uma")
        .read_json("leaf_get", json!({"site": "lab-en", "leaf": leaf}))
        .await
        .expect("draft")
}

async fn assets(app: &TestApp) -> Value {
    app.as_user("uma")
        .read_json("asset_list", json!({}))
        .await
        .expect("assets")
}

#[laravel::test]
async fn ac_embed_01_youtube_uses_the_canonical_url_and_only_known_metadata() {
    let app = lab().await;
    let http = provider(&app).await;
    let result = offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    assert_eq!(
        result,
        json!({
            "provider": "youtube", "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "id": "dQw4w9WgXcQ", "start": 90, "hash": null, "title": "A launch", "caption": null,
            "aspect_ratio": "16/9", "duration": null, "status": "ok", "poster": null,
            "fetched_at": oxleaf::testing::FIXTURE_NOW
        })
    );
    http.assert_sent_count(1).assert_sent(|request| {
        request.url()
            == concat!(
                "https://www.youtube.com/oembed?url=",
                "https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ&format=json"
            )
    });
    assert_eq!(app.run_queue().await, 0);
    assert_eq!(assets(&app).await["total"], 0);
}

#[laravel::test]
async fn ac_embed_02_vimeo_keeps_the_unlisted_hash_and_discards_html_and_thumbnail_urls() {
    let app = lab().await;
    let http = provider(&app).await;
    let value = offline(resolve(&app, VIMEO)).await.expect("Vimeo");
    http.assert_sent(|r| {
        r.url()
            == concat!(
                "https://vimeo.com/api/oembed.json?url=",
                "https%3A%2F%2Fvimeo.com%2F76979871%2F8272103f6e&format=json"
            )
    });
    assert_eq!(value["hash"], "8272103f6e");
    assert_eq!(value["start"], 45);
    assert_eq!(value["aspect_ratio"], "4/3");
    assert_eq!(value["duration"], 61);
    assert!(!value.to_string().contains("doNotStore"));
    assert!(!value.to_string().contains("vimeocdn"));
}

#[laravel::test]
async fn ac_embed_03_refusals_are_typed_and_do_not_echo_the_url() {
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake().with(
                "*",
                client::sequence()
                    .push(403)
                    .push(404)
                    .push(404)
                    .push(429)
                    .push(502)
                    .push(json!({"type": "video", "width": 640, "height": 480})),
            )
        })
        .await;
    offline(async {
        let unknown = resolve(&app, "https://unknown.example/movie")
            .await
            .unwrap_err();
        assert_eq!(
            unknown.to_json()["error"]["issues"][0]["code"],
            "unsupported_provider"
        );
        for (url, reason) in [
            (VIMEO, "private_video"),
            ("https://vimeo.com/76979871", "missing_unlisted_hash"),
            (YOUTUBE, "video_unavailable"),
        ] {
            let error = resolve(&app, url).await.unwrap_err().to_json();
            assert_eq!(error["error"]["reason"], reason, "{error}");
            assert!(!error.to_string().contains("8272103f6e"));
        }
        assert_eq!(
            resolve(&app, YOUTUBE).await.unwrap_err().kind,
            ErrorKind::RateLimited
        );
        assert_eq!(
            resolve(&app, YOUTUBE).await.unwrap_err().kind,
            ErrorKind::Unavailable
        );
        assert_eq!(
            resolve(&app, VIMEO).await.unwrap_err().to_json()["error"]["reason"],
            "private_video"
        );
    })
    .await;
    http.assert_sent_count(6);
}

async fn denied_redirect(location: &str) {
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake().with(
                "*",
                client::response().status(302).header("Location", location),
            )
        })
        .await;
    assert_eq!(
        offline(resolve(&app, YOUTUBE)).await.unwrap_err().kind,
        ErrorKind::Unavailable
    );
    http.assert_sent_count(1);
}

#[laravel::test]
async fn ac_embed_04_every_hop_requires_https() {
    denied_redirect("http://www.youtube.com/oembed").await;
}

#[laravel::test]
async fn ac_embed_05_only_an_exact_provider_host_on_the_default_port_without_credentials() {
    for location in [
        "https://www.youtube.com.example.org/video",
        "https://www.youtube.com:8443/video",
        "https://name:secret@www.youtube.com/",
        "//vimeo.com/api/oembed.json",
    ] {
        denied_redirect(location).await;
    }
}

#[laravel::test]
async fn ac_embed_06_relative_redirects_are_checked_again_and_loops_are_bounded() {
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake().with(
                "*",
                client::response().status(307).header("location", "/next"),
            )
        })
        .await;
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let result = with_embed_dns(
        move |_| {
            let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
            async move {
                if first {
                    public()
                } else {
                    vec![IpAddr::from([127, 0, 0, 1])]
                }
            }
        },
        resolve(&app, YOUTUBE),
    )
    .await;
    assert_eq!(result.unwrap_err().kind, ErrorKind::Unavailable);
    http.assert_sent_count(1);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        offline(resolve(&app, YOUTUBE)).await.unwrap_err().kind,
        ErrorKind::Unavailable
    );
    http.assert_sent_count(5);
}

async fn denied_dns(answers: &[&str]) {
    let app = lab().await;
    let http = provider(&app).await;
    for answer in answers {
        let address: IpAddr = answer.parse().expect("address");
        let result = with_embed_dns(
            move |_| async move {
                let mut ips = public();
                ips.push(address);
                ips
            },
            resolve(&app, YOUTUBE),
        )
        .await;
        assert_eq!(result.unwrap_err().kind, ErrorKind::Unavailable, "{answer}");
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn ac_embed_07_mixed_dns_answers_cannot_include_private_or_special_addresses() {
    denied_dns(&[
        "10.1.1.1",
        "172.16.0.1",
        "192.168.10.1",
        "fc00::1",
        "fd00::2",
        "::ffff:10.0.0.1",
        "100.64.0.1",
        "0.0.0.0",
        "::",
        "224.0.0.1",
        "::ffff:127.0.0.1",
        "2002:7f00:1::",
        "64:ff9b::a00:1",
    ])
    .await;
}

#[laravel::test]
async fn ac_embed_08_loopback_is_blocked_on_both_families() {
    denied_dns(&["127.0.0.1", "127.1.2.3", "::1"]).await;
}

#[laravel::test]
async fn ac_embed_09_link_local_is_blocked_on_both_families() {
    denied_dns(&["169.254.169.254", "fe80::1"]).await;
}

#[laravel::test]
async fn ac_embed_10_the_request_keeps_the_tls_name_and_uses_a_single_dns_lookup() {
    let app = lab().await;
    let http = provider(&app).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    with_embed_dns(
        move |host| {
            assert_eq!(host, "www.youtube.com");
            assert_eq!(seen.fetch_add(1, Ordering::SeqCst), 0);
            async { public() }
        },
        resolve(&app, YOUTUBE),
    )
    .await
    .expect("one address");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    http.assert_sent(|r| r.url().starts_with("https://www.youtube.com/"));
}

#[laravel::test]
async fn ac_embed_11_limits_both_announced_and_streamed_body_size() {
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake().with(
                "*",
                client::sequence()
                    .push(
                        client::response()
                            .header("Content-Length", "65537")
                            .json(reply()),
                    )
                    .push(client::response().body(format!("{}{}", reply(), " \n".repeat(33_000)))),
            )
        })
        .await;
    for _ in 0..2 {
        assert_eq!(
            offline(resolve(&app, YOUTUBE)).await.unwrap_err().kind,
            ErrorKind::Unavailable
        );
    }
    http.assert_sent_count(2);
}

#[laravel::test]
async fn ac_embed_12_the_total_deadline_includes_dns() {
    let app = lab().await;
    let http = provider(&app).await;
    let result = with_embed_dns(|_| std::future::pending(), resolve(&app, YOUTUBE)).await;
    assert_eq!(result.unwrap_err().kind, ErrorKind::Unavailable);
    http.assert_nothing_sent();
}

#[laravel::test]
async fn ac_embed_13_rate_limit_precedes_outbound_io_and_is_per_host() {
    let app = lab().await;
    let http = provider(&app).await;
    offline(async {
        for _ in 0..60 {
            resolve(&app, YOUTUBE).await.expect("in quota");
        }
        let error = resolve(&app, YOUTUBE).await.expect_err("limited");
        assert_eq!(error.kind, ErrorKind::RateLimited);
        assert!(
            error.to_json()["error"]["retry_after_seconds"]
                .as_u64()
                .unwrap()
                > 0
        );
        resolve(&app, VIMEO).await.expect("Vimeo has its own quota");
    })
    .await;
    http.assert_sent_count(61);
}

#[laravel::test]
async fn ac_ftype_70_a_save_is_offline_and_takes_only_editor_input() {
    let app = lab().await;
    let http = provider(&app).await;
    for member in [
        "aspect_ratio",
        "duration",
        "provider",
        "id",
        "status",
        "html",
    ] {
        let mut video = json!({"url": YOUTUBE});
        video[member] = json!("invented");
        assert_eq!(
            create(&app, video).await.unwrap_err().kind,
            ErrorKind::InvalidInput,
            "{member}"
        );
    }
    let saved = create(&app, json!({"url": YOUTUBE, "title": "Title"}))
        .await
        .expect("offline save");
    let leaf = &saved["leaf"];
    assert_eq!(
        draft(&app, leaf).await["fields"]["video"]["status"],
        "pending"
    );
    assert_eq!(app.run_queue().await, 0);
    app.as_user("uma")
        .dispatch_json(
            "leaf_publish",
            json!({
                "leaf": leaf, "site": "lab-en", "base_version": saved["version"]
            }),
        )
        .await
        .expect("publish");
    let page = app.request("GET", "/").send().await;
    assert_eq!(page.status, 200, "{}", page.text());
    http.assert_nothing_sent();
}

#[laravel::test]
async fn ac_ast_79_youtube_poster_is_a_local_image_and_an_indexed_usage() {
    let app = lab().await;
    let http = provider(&app).await;
    let metadata = offline(resolve(&app, YOUTUBE)).await.expect("YouTube");
    let created = create(&app, json!({"url": YOUTUBE}))
        .await
        .expect("insert resolved URL");
    let leaf = &created["leaf"];
    let before = draft(&app, leaf).await;
    assert_eq!(before["fields"]["video"], metadata);
    assert_eq!(assets(&app).await["total"], 0);
    http.assert_sent_count(1);
    assert!(offline(app.run_queue()).await >= 1);
    http.assert_sent_count(2).assert_sent(|r| r.url() == MAX);
    let list = assets(&app).await;
    assert_eq!(list["total"], 1, "{list}");
    let image = &list["items"][0];
    assert_eq!(image["kind"], "image", "{image}");
    let value = draft(&app, leaf).await;
    assert_eq!(
        value["fields"]["video"]["poster"],
        json!({"source": "provider", "asset": image["id"]}),
        "{value}"
    );
    let usages = app
        .as_user("uma")
        .read_json("asset_usages", json!({"asset": image["id"]}))
        .await
        .expect("poster usage");
    assert_eq!(usages["total"], 1, "{usages}");
    assert_eq!(app.run_queue().await, 0);
    let published = app
        .as_user("uma")
        .dispatch_json(
            "leaf_publish",
            json!({
                "leaf": leaf, "site": "lab-en", "base_version": value["version"]
            }),
        )
        .await
        .expect("publish after import");
    assert_eq!(published["status"], "published");
    let page = app.request("GET", "/").send().await;
    assert_eq!(page.status, 200, "{}", page.text());
    assert!(!page.text().contains("ytimg.com"));
    http.assert_sent_count(2);
}

#[laravel::test]
async fn ac_ast_80_missing_max_resolution_falls_back_to_high_quality() {
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake()
                .with(YT_INFO, reply())
                .with(MAX, 404)
                .with(HQ, client::response().body(file("quad.jpg")))
                .prevent_stray_requests()
        })
        .await;
    offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let created = create(&app, json!({"url": YOUTUBE})).await.expect("create");
    offline(app.run_queue()).await;
    let sent = http.sent();
    assert_eq!(sent[1].url(), MAX);
    assert_eq!(sent[2].url(), HQ);
    let saved = draft(&app, &created["leaf"]).await;
    assert_eq!(
        saved["fields"]["video"]["poster"]["source"], "provider",
        "{saved}"
    );
}

#[laravel::test]
async fn ac_ast_81_vimeo_copies_its_thumbnail_and_saves_the_video_facts() {
    let app = lab().await;
    let http = provider(&app).await;
    offline(resolve(&app, VIMEO)).await.expect("Vimeo");
    let saved = create(&app, json!({"url": VIMEO, "title": "Editorial title"}))
        .await
        .expect("draft");
    offline(app.run_queue()).await;
    let current = draft(&app, &saved["leaf"]).await;
    let value = &current["fields"]["video"];
    assert_eq!(value["poster"]["source"], "provider", "{current}");
    assert_eq!(value["title"], "Editorial title");
    assert_eq!(value["aspect_ratio"], "4/3");
    assert_eq!(value["duration"], 61);
    assert_eq!(value["start"], 45);
    assert_eq!(value["status"], "ok");
    assert!(!value.to_string().contains("vimeocdn.com"));
    http.assert_sent_count(2)
        .assert_sent(|r| r.url() == THUMBNAIL);
}

#[laravel::test]
async fn ac_ast_82_custom_poster_wins_over_the_job_and_a_later_refresh() {
    let app = lab().await;
    let http = provider(&app).await;
    let user = app.as_user("uma");
    let custom = uploads(&app, &user, "quad.png", "")
        .await
        .expect("custom image");
    offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let saved = create(&app, json!({"url": YOUTUBE})).await.expect("create");
    let leaf = &saved["leaf"];
    let changed = user
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": leaf, "site": "lab-en", "base_version": saved["version"],
                "fields": {"video": {"url": YOUTUBE, "title": "My title", "poster": custom.id()}}
            }),
        )
        .await
        .expect("custom poster");
    offline(app.run_queue()).await;
    offline(resolve(&app, YOUTUBE)).await.expect("refresh");
    user.dispatch_json(
        "leaf_update",
        json!({
            "leaf": leaf, "site": "lab-en", "base_version": changed["version"],
            "fields": {"video": {"url": YOUTUBE, "title": "New title"}}
        }),
    )
    .await
    .expect("save refreshed video");
    offline(app.run_queue()).await;
    let value = draft(&app, leaf).await;
    assert_eq!(
        value["fields"]["video"]["poster"],
        json!({"asset": custom.id(), "source": "custom"})
    );
    assert_eq!(assets(&app).await["total"], 1);
    http.assert_sent_count(2)
        .assert_not_sent(|r| r.url().contains("ytimg.com"));
}

#[laravel::test]
async fn ac_ast_83_new_video_wins_and_an_editor_without_upload_cannot_import() {
    let app = lab().await;
    let http = provider(&app).await;
    offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let saved = create(&app, json!({"url": YOUTUBE})).await.expect("create");
    let leaf = &saved["leaf"];
    app.as_user("uma")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": leaf, "site": "lab-en", "base_version": saved["version"],
                "fields": {"video": {"url": VIMEO, "title": "Replacement"}}
            }),
        )
        .await
        .expect("replace");
    offline(app.run_queue()).await;
    let value = draft(&app, leaf).await;
    assert_eq!(value["fields"]["video"]["provider"], "vimeo");
    assert_eq!(value["fields"]["video"]["status"], "pending");
    app.as_user("wim")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": leaf, "site": "lab-en", "base_version": value["version"],
                "fields": {"video": {"url": YOUTUBE}}
            }),
        )
        .await
        .expect("edit without asset upload");
    assert_eq!(offline(app.run_queue()).await, 0);
    assert_eq!(assets(&app).await["total"], 0);
    http.assert_sent_count(1);
}

#[laravel::test]
async fn ac_adata_59_admin_denies_readers_and_anonymous_requests_before_network_io() {
    let app = lab().await;
    let http = provider(&app).await;
    let endpoint = "/admin/api/reads/embed_resolve";
    let args = json!({"url": YOUTUBE});
    for (user, status) in [(None, 401), (Some("vic"), 403), (Some("uma"), 200)] {
        let response = offline(post(&app, user, endpoint, args.clone())).await;
        assert_eq!(response.status, status, "{}", response.text());
        if status == 200 {
            assert_eq!(response.json()["data"]["title"], "A launch");
        }
    }
    http.assert_sent_count(1);
}

#[laravel::test]
async fn ac_cli_34_the_generated_command_returns_the_same_metadata() {
    let app = lab().await;
    let http = provider(&app).await;
    let output = offline(app.command(&[
        "oxleaf:embed:resolve",
        "--url",
        YOUTUBE,
        "--as",
        "uma@asset-lab.test",
    ]))
    .await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    let value = crate::cli::one_json_line(&output.stdout);
    assert_eq!(value, offline(resolve(&app, YOUTUBE)).await.expect("read"));
    http.assert_sent_count(2);
}

#[laravel::test]
async fn ac_mcp_53_the_agent_tool_resolves_a_video_and_returns_typed_errors() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let http = provider(&app).await;
    let response = offline(crate::mcp::call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "embed_resolve",
        json!({"url": YOUTUBE}),
    ))
    .await;
    let value = crate::mcp::structured(&response);
    assert_eq!(value["title"], "A launch", "{value}");
    let bad = offline(crate::mcp::call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "embed_resolve",
        json!({"url": "https://unsupported.test/"}),
    ))
    .await;
    let error = crate::mcp::tool_error(&bad);
    assert_eq!(
        error["issues"][0]["code"], "unsupported_provider",
        "{error}"
    );
    http.assert_sent_count(1);
}

#[laravel::test]
async fn ac_ast_84_a_provider_cannot_supply_a_different_image_origin_or_path() {
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake()
                .with(
                    VM_INFO,
                    json!({
                        "type": "video", "title": "Vimeo", "width": 640, "height": 360,
                        "thumbnail_url": "https://untrusted.example/video/picture.jpg"
                    }),
                )
                .prevent_stray_requests()
        })
        .await;
    let value = offline(resolve(&app, VIMEO))
        .await
        .expect("metadata without safe thumbnail");
    assert_eq!(value["status"], "ok");
    let saved = create(&app, json!({"url": VIMEO})).await.expect("create");
    assert_eq!(offline(app.run_queue()).await, 0);
    assert!(draft(&app, &saved["leaf"]).await["fields"]["video"]["poster"].is_null());
    http.assert_sent_count(1);
}

#[laravel::test]
async fn ac_ast_85_poster_downloads_check_redirects_size_and_the_file_itself() {
    for unsafe_image in [
        client::response()
            .status(302)
            .header("Location", "https://untrusted.example/thumbnail"),
        client::response()
            .header("Content-Length", "5242881")
            .body(file("quad.jpg")),
        client::response()
            .header("Content-Type", "image/jpeg")
            .body(file("script.svg")),
    ] {
        let app = lab().await;
        let http = app
            .scope(async move || {
                client::fake()
                    .with(YT_INFO, reply())
                    .with(MAX, unsafe_image)
                    .prevent_stray_requests()
            })
            .await;
        offline(resolve(&app, YOUTUBE)).await.expect("metadata");
        let saved = create(&app, json!({"url": YOUTUBE})).await.expect("create");
        assert_eq!(offline(app.run_queue()).await, 1);
        assert!(draft(&app, &saved["leaf"]).await["fields"]["video"]["poster"].is_null());
        assert_eq!(assets(&app).await["total"], 0);
        http.assert_sent_count(2);
    }
}

mod collection {
    use oxleaf::prelude::*;

    #[derive(ContentType)]
    pub struct Playlist {
        pub title: String,
        pub blocks: Blocks<Content>,
    }

    #[derive(BlockSet)]
    pub enum Content {
        Gallery(Gallery),
    }

    #[derive(Block)]
    pub struct Gallery {
        pub clips: List<Clip>,
    }

    #[derive(FieldGroup)]
    pub struct Clip {
        pub video: Option<Embed>,
    }
}

#[laravel::test]
async fn ac_ast_86_nested_videos_keep_their_item_ids_and_share_one_poster_after_a_reorder() {
    let app = asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<collection::Playlist>();
    })
    .build()
    .await;
    let http = provider(&app).await;
    offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let saved = app
        .as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en", "content_type": "playlist",
                "fields": {"title": "Playlist", "blocks": [{"_type": "gallery", "clips": [
                    {"video": {"url": YOUTUBE, "title": "First"}},
                    {"video": {"url": YOUTUBE, "title": "Second"}},
                    {"video": {"url": VIMEO, "title": "Other"}}
                ]}]}
            }),
        )
        .await
        .expect("create playlist");
    let leaf = &saved["leaf"];
    let mut before = draft(&app, leaf).await;
    let blocks = &mut before["fields"]["blocks"];
    let clips = blocks[0]["clips"].as_array_mut().expect("clips");
    let first = clips[0]["_uid"].clone();
    assert!(first.is_string());
    clips.reverse();
    app.as_user("uma").dispatch_json("leaf_update",json!({
        "site": "lab-en", "leaf": leaf, "base_version": saved["version"], "fields": {"blocks": blocks}
    }),
    ).await.expect("reorder");
    offline(app.run_queue()).await;
    let after = draft(&app, leaf).await;
    let clips = &after["fields"]["blocks"][0]["clips"];
    assert_eq!(clips[2]["_uid"], first);
    assert_eq!(clips[2]["video"]["title"], "First");
    assert_eq!(clips[2]["video"]["poster"]["source"], "provider", "{clips}");
    assert_eq!(clips[2]["video"]["poster"], clips[1]["video"]["poster"]);
    assert_eq!(clips[0]["video"]["title"], "Other");
    assert!(clips[0]["video"]["poster"].is_null());
    http.assert_sent_count(2);
    assert_eq!(assets(&app).await["total"], 1);
}

#[laravel::test]
async fn ac_ftype_71_only_definitive_refusals_are_stored_as_unavailable() {
    let app = lab().await;
    let http = app
        .scope(async || client::fake().with(VM_INFO, 403).with(YT_INFO, 503))
        .await;
    offline(resolve(&app, VIMEO)).await.unwrap_err();
    offline(resolve(&app, YOUTUBE)).await.unwrap_err();
    let saved = app.as_user("uma").dispatch_json("leaf_create", json!({
        "site": "lab-en", "content_type": "episode", "fields": {
            "title": "Episode", "video": {"url": VIMEO, "title": "Private"}, "extra": {"url": YOUTUBE}
        }
    }),
    ).await.expect("a temporary failure need not block saving");
    let value = draft(&app, &saved["leaf"]).await;
    assert_eq!(value["fields"]["video"]["status"], "unavailable");
    assert!(value["fields"]["video"]["fetched_at"].is_string());
    assert_eq!(value["fields"]["extra"]["status"], "pending");
    assert!(value["fields"]["extra"]["fetched_at"].is_null());
    assert_eq!(offline(app.run_queue()).await, 0);
    http.assert_sent_count(2);
}

mod shared_cache {
    laravel::cache::tables!();
}

/// Run the starter's real Laravel cache migration, then cross the CLI, HTTP and queue
/// boundaries. A memory-only cache would not exercise the database during a draft write.
#[laravel::test]
async fn ac_ast_87_the_cli_and_job_share_the_database_cache_with_the_editor() {
    let app = asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<media::Episode>();
    })
    .env("CACHE_STORE", "database")
    .build()
    .await;
    app.scope(async || laravel::db::transaction(async |tx| shared_cache::migrate(tx).await).await)
        .await
        .expect("framework cache tables");
    let http = provider(&app).await;
    let output = offline(app.command(&[
        "oxleaf:embed:resolve",
        "--url",
        VIMEO,
        "--as",
        "uma@asset-lab.test",
    ]))
    .await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(app.database().count("cache").await > 0);
    let response = post(&app, Some("uma"), "/admin/api/actions/leaf_create", json!({
        "site": "lab-en", "content_type": "episode", "fields": {"title": "Episode", "video": {"url": VIMEO}}
    }),
    ).await;
    assert_eq!(response.status, 200, "{}", response.text());
    let saved = &response.json()["data"];
    assert_eq!(
        draft(&app, &saved["leaf"]).await["fields"]["video"]["duration"],
        61
    );
    http.assert_sent_count(1);
    offline(app.run_queue()).await;
    let current = draft(&app, &saved["leaf"]).await;
    assert_eq!(
        current["fields"]["video"]["poster"]["source"], "provider",
        "{current}"
    );
    // The application also holds unrelated locks, for example for the admin session.
    let locks = app
        .database()
        .query("SELECT key FROM cache_locks", &[])
        .await;
    assert!(
        !locks.iter().any(|row| row["key"]
            .as_str()
            .is_some_and(|key| key.contains("oxleaf:embed:"))),
        "{locks:?}"
    );
    http.assert_sent_count(2);
}

#[laravel::test]
async fn ac_embed_14_a_quota_store_failure_and_malformed_replies_never_become_metadata() {
    for store in ["database", "discard"] {
        let unavailable = asset_lab::with(asset_lab::configure)
            .env("CACHE_STORE", store)
            .env("OXLEAF_MCP_RATE_LIMIT", "0")
            .build()
            .await;
        let stopped = provider(&unavailable).await;
        assert_eq!(
            offline(resolve(&unavailable, YOUTUBE))
                .await
                .unwrap_err()
                .kind,
            ErrorKind::Unavailable,
        );
        stopped.assert_nothing_sent();
    }
    let app = lab().await;
    let http = app
        .scope(async || {
            client::fake().with("*",client::sequence()
        .push("<html>challenge</html>")
        .push(json!({"type": "rich", "width": 640, "height": 480, "title": "Not a video"}))
        .push(json!({"type": "video", "width": 640, "height": 0, "title": "Impossible dimensions"}))
        .push(json!({"type": "video", "width": 640, "height": 480, "title": "Unsafe\u{0007}title"})))
        })
        .await;
    for _ in 0..4 {
        assert_eq!(
            offline(resolve(&app, YOUTUBE)).await.unwrap_err().kind,
            ErrorKind::Unavailable
        );
    }
    let saved = create(&app, json!({"url": YOUTUBE}))
        .await
        .expect("offline save");
    assert_eq!(
        draft(&app, &saved["leaf"]).await["fields"]["video"]["status"],
        "pending"
    );
    http.assert_sent_count(4);
}

/// A second resolution of one video can arrive between the first save and its worker.
#[laravel::test]
async fn a_refresh_during_the_queue_wait_does_not_strand_the_first_draft() {
    let app = lab().await;
    let http = provider(&app).await;
    let first = offline(resolve(&app, YOUTUBE))
        .await
        .expect("first metadata");
    let saved = create(&app, json!({"url": YOUTUBE, "title": "First"}))
        .await
        .expect("create");
    let leaf = &saved["leaf"];
    app.clock().advance(std::time::Duration::from_secs(10));
    let second = offline(resolve(&app, YOUTUBE)).await.expect("refresh");
    assert_ne!(first["fetched_at"], second["fetched_at"]);
    app.as_user("uma")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": leaf, "site": "lab-en", "base_version": saved["version"],
                "fields": {"extra": {"url": YOUTUBE, "title": "Second"}}
            }),
        )
        .await
        .expect("add the second video");
    offline(app.run_queue()).await;
    let current = draft(&app, leaf).await;
    let fields = &current["fields"];
    assert_eq!(fields["video"]["fetched_at"], first["fetched_at"]);
    assert_eq!(fields["extra"]["fetched_at"], second["fetched_at"]);
    assert_eq!(fields["video"]["poster"]["source"], "provider", "{current}");
    assert_eq!(fields["video"]["poster"], fields["extra"]["poster"]);
    assert_eq!(assets(&app).await["total"], 1);
    http.assert_sent_count(3);
}

/// `leaf_update` of `fields` on the working draft.
async fn update(app: &TestApp, leaf: &Value, fields: Value) -> Value {
    let version = draft(app, leaf).await["version"].clone();
    app.as_user("uma")
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": leaf, "site": "lab-en", "base_version": version, "fields": fields }),
        )
        .await
        .expect("update");
    draft(app, leaf).await["fields"].clone()
}

#[laravel::test]
async fn ac_ftype_72_a_write_changes_the_start_and_the_caption_and_keeps_the_metadata_it_names() {
    let app = lab().await;
    let _http = provider(&app).await;
    let first = offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let created = create(&app, json!({ "url": YOUTUBE }))
        .await
        .expect("create");
    let leaf = &created["leaf"];
    app.clock().advance(std::time::Duration::from_secs(10));
    let second = offline(resolve(&app, YOUTUBE)).await.expect("refresh");

    let url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    let mut write = json!({
        "url": url, "start": null, "title": "Mine", "caption": " On stage ", "poster": null,
        "fetched_at": first["fetched_at"]
    });
    let edited = update(&app, leaf, json!({ "video": write })).await["video"].clone();
    write["fetched_at"] = second["fetched_at"].clone();
    let refreshed = update(&app, leaf, json!({ "video": write })).await["video"].clone();
    let restarted = update(&app, leaf, json!({ "video": { "url": YOUTUBE } })).await;

    assert_eq!(edited["start"], json!(null), "{edited}");
    assert_eq!(edited["title"], "Mine");
    assert_eq!(edited["caption"], "On stage");
    assert_eq!(edited["fetched_at"], first["fetched_at"]);
    assert_eq!(refreshed["fetched_at"], second["fetched_at"]);
    assert_eq!(restarted["video"]["start"], 90);
    assert_eq!(restarted["video"]["caption"], "On stage");
}

#[laravel::test]
async fn ac_ast_88_no_poster_of_its_own_gives_a_video_the_image_of_its_provider() {
    let app = lab().await;
    let http = provider(&app).await;
    let custom = uploads(&app, &app.as_user("uma"), "quad.png", "")
        .await
        .expect("custom image");
    offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let created = create(&app, json!({ "url": YOUTUBE, "poster": custom.id() }))
        .await
        .expect("create");
    let leaf = &created["leaf"];
    assert_eq!(offline(app.run_queue()).await, 0);

    update(
        &app,
        leaf,
        json!({ "video": { "url": YOUTUBE, "poster": null } }),
    )
    .await;
    offline(app.run_queue()).await;
    let video = draft(&app, leaf).await["fields"]["video"].clone();
    // The same video elsewhere, as "Duplicate" and a paste bring it along: nothing to fetch.
    let copy = json!({ "url": YOUTUBE, "title": "Copy", "poster": video["poster"] });
    let fields = update(&app, leaf, json!({ "extra": copy })).await;

    assert_eq!(video["poster"]["source"], "provider", "{video}");
    assert_eq!(fields["extra"]["poster"], video["poster"]);
    assert_eq!(offline(app.run_queue()).await, 0);
    http.assert_sent_count(2);
}

async fn story_lab() -> TestApp {
    asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<media::Story>();
    })
    .build()
    .await
}

fn embed_node(attrs: Value) -> Value {
    json!({ "type": "embed", "attrs": attrs })
}

#[laravel::test]
async fn ac_embed_15_a_video_in_rich_text_takes_its_metadata_and_poster_like_a_field() {
    let app = story_lab().await;
    let http = provider(&app).await;
    let custom = uploads(&app, &app.as_user("uma"), "quad.png", "")
        .await
        .expect("custom image");
    let found = offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let body = json!({ "type": "doc", "content": [
        embed_node(json!({ "url": YOUTUBE })),
        { "type": "blockquote", "content": [
            embed_node(json!({ "url": YOUTUBE, "title": "Again" })),
            embed_node(json!({ "url": YOUTUBE, "title": "Mine", "poster": custom.id() })),
            embed_node(json!({ "url": VIMEO, "title": "Other" }))
        ] }
    ] });
    let created = app
        .as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en", "content_type": "story",
                "fields": { "title": "Story", "body": body }
            }),
        )
        .await
        .expect("create story");
    let leaf = &created["leaf"];
    let saved = draft(&app, leaf).await["fields"]["body"]["content"].clone();
    assert_eq!(saved[0]["attrs"], found);

    offline(app.run_queue()).await;

    let body = draft(&app, leaf).await["fields"]["body"].clone();
    let first = &body["content"][0]["attrs"];
    let quoted = &body["content"][1]["content"];
    assert_eq!(first["poster"]["source"], "provider", "{body}");
    assert_eq!(quoted[0]["attrs"]["poster"], first["poster"]);
    assert_eq!(quoted[0]["attrs"]["title"], "Again");
    assert_eq!(
        quoted[1]["attrs"]["poster"],
        json!({ "asset": custom.id(), "source": "custom" })
    );
    assert_eq!(quoted[2]["attrs"]["status"], "pending");
    assert!(quoted[2]["attrs"]["poster"].is_null());
    http.assert_sent_count(2);
    let usages = app
        .as_user("uma")
        .read_json("asset_usages", json!({ "asset": first["poster"]["asset"] }))
        .await
        .expect("poster usage");
    assert_eq!(usages["total"], 1, "{usages}");

    // An unchanged echo is no change, and nobody can invent metadata here either.
    assert_eq!(
        update(&app, leaf, json!({ "body": body })).await["body"],
        body
    );
    let forged = app
        .as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en", "content_type": "story",
                "fields": { "title": "Forged", "body": { "type": "doc", "content": [
                    embed_node(json!({ "url": VIMEO, "duration": 5 }))
                ] } }
            }),
        )
        .await
        .expect_err("forged metadata");
    assert_eq!(forged.kind, ErrorKind::InvalidInput);
}

const PLAYERS: &str = "https://www.youtube-nocookie.com https://player.vimeo.com";

/// The asset lab with an episode type, whose renderer answers HTML.
fn html_lab(csp: Option<&str>) -> TestAppBuilder {
    let renderer = PropsJsonRenderer::new().head_page();
    asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<media::Episode>();
    })
    .renderer(match csp {
        Some(policy) => renderer.header("Content-Security-Policy", policy),
        None => renderer,
    })
}

fn policies(response: &TestResponse) -> Vec<&str> {
    response
        .headers
        .iter()
        .filter(|(name, _)| name == "content-security-policy")
        .map(|(_, value)| value.as_str())
        .collect()
}

async fn publish_doc(app: &TestApp) -> Value {
    let created = app
        .as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({ "site": "lab-en", "content_type": "doc", "fields": { "title": "Doc" } }),
        )
        .await
        .expect("a doc without a video");
    app.as_user("uma")
        .dispatch_json(
            "leaf_publish",
            json!({
                "leaf": created["leaf"], "site": "lab-en", "base_version": created["version"]
            }),
        )
        .await
        .expect("publish");
    created["leaf"].clone()
}

struct SitePolicy;

impl laravel::foundation::ServiceProvider for SitePolicy {
    fn register(&self, app: &mut laravel::container::Registrar) {
        app.middleware().web(|web| {
            web.append(site_policy);
        });
    }
}

#[middleware]
async fn site_policy(request: Request, next: Next) -> Response {
    next.run(request).await.with_header(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; frame-src https://maps.example",
    )
}

#[laravel::test]
async fn ac_route_35_without_a_limit_on_frames_the_policy_stays_as_it_is() {
    let silent = html_lab(None).build().await;
    let images = html_lab(Some("img-src *")).build().await;
    // A schema without an embed field, whose policy does limit frames.
    let plain = asset_lab::with(asset_lab::configure)
        .renderer(
            PropsJsonRenderer::new()
                .head_page()
                .header("Content-Security-Policy", "default-src 'self'"),
        )
        .build()
        .await;

    for (app, expected) in [
        (&silent, vec![]),
        (&images, vec!["img-src *"]),
        (&plain, vec!["default-src 'self'"]),
    ] {
        publish_doc(app).await;
        let page = app.request("GET", "/").send().await;
        assert_eq!(page.status, 200, "{}", page.text());
        assert_eq!(policies(&page), expected);
    }
}

#[laravel::test]
async fn ac_route_36_the_players_join_a_policy_that_limits_frames() {
    let rendered = html_lab(Some("default-src 'self'; script-src 'self'"))
        .build()
        .await;
    publish_doc(&rendered).await;
    let middleware = html_lab(None).provider(SitePolicy).build().await;
    publish_doc(&middleware).await;

    let page = rendered.request("GET", "/").send().await;
    let missing = middleware.request("GET", "/missing").send().await;
    let middleware = middleware.request("GET", "/").send().await;

    assert_eq!(
        policies(&page),
        [format!(
            "default-src 'self'; script-src 'self'; frame-src 'self' {PLAYERS}"
        )]
    );
    let expected = [format!(
        "default-src 'self'; frame-src https://maps.example {PLAYERS}"
    )];
    assert_eq!(policies(&middleware), expected);
    assert_eq!(missing.status, 404);
    assert_eq!(policies(&missing), expected);

    // An answer that is no page keeps the policy of the site.
    let props = asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<media::Episode>();
    })
    .renderer(PropsJsonRenderer::new().header("Content-Security-Policy", "default-src 'self'"))
    .build()
    .await;
    publish_doc(&props).await;
    let json = props.request("GET", "/").send().await;
    assert_eq!(json.status, 200, "{}", json.text());
    assert_eq!(policies(&json), ["default-src 'self'"]);
}

#[laravel::test]
async fn ac_route_37_a_text_that_allows_videos_lets_the_players_in() {
    let app = asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.content_type::<media::Story>();
    })
    .renderer(
        PropsJsonRenderer::new()
            .head_page()
            .header("Content-Security-Policy", "default-src 'self'"),
    )
    .build()
    .await;
    publish_doc(&app).await;

    let page = app.request("GET", "/").send().await;

    assert_eq!(
        policies(&page),
        [format!("default-src 'self'; frame-src 'self' {PLAYERS}")]
    );
}

#[laravel::test]
async fn ac_pvw_47_a_preview_keeps_the_limit_on_frames_with_the_players() {
    for (policy, before, after) in [
        (None, "", String::new()),
        (
            Some("default-src 'self'"),
            "default-src 'self'; ",
            format!("; frame-src 'self' {PLAYERS}"),
        ),
    ] {
        let app = html_lab(policy).build().await;
        let leaf = publish_doc(&app).await;
        let link = app
            .as_user("uma")
            .read_json("preview_url", json!({ "leaf": leaf, "site": "lab-en" }))
            .await
            .expect("uma may preview the doc");
        let url = link["url"].as_str().expect("a url");
        let target = &url[url.find("/?").or_else(|| url.find("/doc")).expect("a path")..];

        let preview = app.request("GET", target).site("lab-en").send().await;

        assert_eq!(preview.status, 200, "{}", preview.text());
        let admin = app
            .resolve::<oxleaf::site::SiteRegistry>()
            .admin_origin()
            .to_owned();
        assert_eq!(
            policies(&preview),
            [format!("{before}frame-ancestors 'self' {admin}{after}")]
        );
    }
}

/// The attributes of the videos in the body of a story, in order.
fn videos(fields: &Value) -> Vec<Value> {
    fields["body"]["content"]
        .as_array()
        .expect("content")
        .iter()
        .filter(|node| node["type"] == "embed")
        .map(|node| node["attrs"].clone())
        .collect()
}

async fn create_story(app: &TestApp, body: Value) -> Result<Value, Box<Error>> {
    app.as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en", "content_type": "story",
                "fields": { "title": "Story", "body": body }
            }),
        )
        .await
        .map_err(Box::new)
}

#[laravel::test]
async fn ac_embed_16_a_video_that_moves_keeps_its_metadata_after_its_resolution_expired() {
    let app = lab().await;
    let _http = provider(&app).await;
    offline(resolve(&app, VIMEO)).await.expect("metadata");
    let created = create(&app, json!({ "url": VIMEO })).await.expect("create");
    let leaf = &created["leaf"];
    app.scope(async || laravel::cache::flush().await)
        .await
        .expect("an empty cache");

    let moved = json!({
        "url": "https://vimeo.com/76979871/8272103f6e", "start": null, "title": "Moved",
        "caption": null, "poster": null
    });
    let fields = update(&app, leaf, json!({ "video": null, "extra": moved })).await;

    let video = &fields["extra"];
    assert_eq!(video["aspect_ratio"], "4/3", "{video}");
    assert_eq!(video["duration"], 61);
    assert_eq!(video["status"], "ok");
    assert_eq!(video["title"], "Moved");
    assert_eq!(video["start"], json!(null));
}

#[laravel::test]
async fn ac_embed_17_a_text_is_searched_for_videos_whatever_members_it_has() {
    let app = story_lab().await;
    let forged = embed_node(json!({ "url": VIMEO, "title": "Forged", "duration": 5 }));

    for url in [json!(null), json!(VIMEO), json!("x")] {
        let body = json!({ "type": "doc", "url": url, "content": [forged] });
        let error = create_story(&app, body).await.expect_err("forged metadata");
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{url}");
    }
}

#[laravel::test]
async fn ac_embed_18_a_second_video_takes_nothing_the_editor_gave_the_first() {
    let app = story_lab().await;
    let first = embed_node(json!({
        "url": YOUTUBE, "title": "Clip", "caption": "Only the clip"
    }));
    let created = create_story(&app, json!({ "type": "doc", "content": [first] }))
        .await
        .expect("create story");
    let leaf = &created["leaf"];
    let mut body = draft(&app, leaf).await["fields"]["body"].clone();
    let kept = body["content"][0].clone();
    let second = embed_node(json!({ "url": "https://youtu.be/dQw4w9WgXcQ", "title": "Full" }));
    body["content"] = json!([second, kept]);

    let found = videos(&update(&app, leaf, json!({ "body": body })).await);

    assert_eq!(found[0]["title"], "Full");
    assert_eq!(found[0]["start"], json!(null));
    assert_eq!(found[0]["caption"], json!(null));
    assert_eq!(found[1], kept["attrs"]);
}

#[laravel::test]
async fn ac_embed_19_a_custom_poster_given_up_makes_room_whatever_metadata_the_write_repeats() {
    let app = lab().await;
    let _http = provider(&app).await;
    let custom = uploads(&app, &app.as_user("uma"), "quad.png", "")
        .await
        .expect("custom image");
    offline(resolve(&app, YOUTUBE)).await.expect("metadata");
    let created = create(&app, json!({ "url": YOUTUBE, "poster": custom.id() }))
        .await
        .expect("create");
    let leaf = &created["leaf"];
    let mut video = draft(&app, leaf).await["fields"]["video"].clone();
    video["poster"] = json!(null);

    update(&app, leaf, json!({ "video": video })).await;
    offline(app.run_queue()).await;

    let video = draft(&app, leaf).await["fields"]["video"].clone();
    assert_eq!(video["poster"]["source"], "provider", "{video}");
}

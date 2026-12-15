//! UPLOAD: asking for an upload, the upload endpoint, finalizing an upload with `CreateAsset`,
//! uploading without a browser, and the sweep of uploads that were never finalized.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use oxleaf::action::ContentEvent;
use oxleaf::testing::faults::Fault;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::assets_support::{
    bytes_of, derivative_rows, file, host_and_path, put, put_with, size_of, ticket, uploads,
    uploads_as, write_on_disk,
};
use crate::schemas::asset_lab;

async fn ux() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

async fn ux_with_fake_disk() -> TestApp {
    TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await
}

fn uid(name: &str) -> String {
    fixture_id(name).to_string()
}

fn at(text: &str) -> laravel::time::Timestamp {
    text.parse().expect("a time")
}

/// An `upload_url` answer as `user` that must succeed.
async fn ticket_of(app: &TestApp, user: &str, name: &str, folder: &str) -> Value {
    let size = file(name).len();
    ticket(&app.as_user(user), name, size, folder)
        .await
        .unwrap_or_else(|error| panic!("upload_url for {name} as {user}: {error}"))
}

/// The one problem of a `ValidationFailed` error: its path, its key and its arguments.
fn only_problem(error: &Error) -> (String, String, Value) {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    let json = error.to_json();
    let problems = json["error"]["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{json:#}");
    (
        problems[0]["path"].as_str().expect("a path").to_owned(),
        problems[0]["key"].as_str().expect("a key").to_owned(),
        problems[0]["args"].clone(),
    )
}

/// The one problem of a 422 answer of the upload endpoint: its key and its arguments.
fn only_problem_of(body: &Value) -> (String, Value) {
    assert_eq!(body["error"]["kind"], "validation_failed", "{body:#}");
    let problems = body["error"]["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{body:#}");
    (
        problems[0]["key"].as_str().expect("a key").to_owned(),
        problems[0]["args"].clone(),
    )
}

/// The page of `audit_list` as `ada`.
async fn audit(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada holds audit.view")
}

/// `ada`'s `asset_list` with an input.
async fn asset_list(app: &TestApp, input: Value) -> Value {
    app.as_user("ada")
        .read_json("asset_list", input)
        .await
        .expect("ada may list the library")
}

/// The number of `oxleaf_assets` rows with this identifier.
async fn asset_rows(app: &TestApp, id: &str) -> usize {
    app.database()
        .query("SELECT id FROM oxleaf_assets WHERE id = $1", &[json!(id)])
        .await
        .len()
}

/// The error of a `CreateAsset` that must fail.
async fn create_fails(app: &TestApp, user: &str, upload: &Value) -> Error {
    app.as_user(user)
        .dispatch_json("asset_create", json!({ "upload": upload }))
        .await
        .map(|value| panic!("CreateAsset as {user} succeeded: {value:#}"))
        .unwrap_or_else(|error| error)
}

#[laravel::test]
async fn ac_upload_01_upload_url_answers_a_signed_put_and_reserves_the_upload() {
    let app = ux().await;

    let answer = ticket_of(&app, "ada", "quad.png", "images").await;

    let upload = answer["upload"].as_str().expect("an upload");
    assert!(uuid::Uuid::parse_str(upload).is_ok(), "{answer:#}");
    assert_eq!(answer["method"], "PUT", "{answer:#}");
    assert_eq!(answer["media_type"], "image/png");
    assert_eq!(answer["filename"], "quad.png");
    assert_eq!(answer["key"], format!("assets/{upload}/quad.png"));
    assert_eq!(answer["expires_at"], "2026-12-01T13:00:00Z");
    assert!(answer.get("mode").is_none(), "{answer:#}");
    assert!(answer.get("headers").is_none(), "{answer:#}");
    let (_, path) = host_and_path(answer["url"].as_str().expect("a URL"));
    let (path, query) = path.split_once('?').expect("a query");
    assert_eq!(path, format!("/__oxleaf/assets/upload/{upload}"));
    let names: Vec<&str> = query
        .split('&')
        .map(|pair| pair.split_once('=').map_or(pair, |(name, _)| name))
        .collect();
    assert!(names.contains(&"expires"), "{query}");
    assert!(names.contains(&"signature"), "{query}");
    let rows = app
        .database()
        .query(
            "SELECT expires_at FROM oxleaf_asset_uploads WHERE id = $1",
            &[json!(upload)],
        )
        .await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["expires_at"], "2026-12-02T12:00:00.000Z");
    assert_eq!(app.database().count("oxleaf_asset_uploads").await, 1);
}

#[laravel::test]
async fn ac_upload_02_upload_url_is_neither_audited_nor_in_the_write_log() {
    let app = ux().await;

    ticket_of(&app, "ada", "quad.png", "").await;

    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert_eq!(audit(&app).await["total"], 10);
}

#[laravel::test]
async fn ac_upload_03_tess_without_assets_upload_is_refused_and_nothing_is_reserved() {
    let app = ux().await;

    let error = ticket(&app.as_user("tess"), "quad.png", file("quad.png").len(), "")
        .await
        .expect_err("tess holds no assets.upload");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(app.database().count("oxleaf_asset_uploads").await, 0);
}

#[laravel::test]
async fn ac_upload_04_an_exe_is_not_an_allowed_type() {
    let app = ux().await;

    let error = ticket(&app.as_user("ada"), "malware.exe", 10, "")
        .await
        .expect_err("no type lists exe");

    let (path, key, _) = only_problem(&error);
    assert_eq!(path, "filename");
    assert_eq!(key, "asset.upload.typeNotAllowed");
}

#[laravel::test]
async fn ac_upload_05_html_is_never_allowed_in_any_case() {
    let app = ux().await;

    for name in ["page.html", "page.HTM"] {
        let error = ticket(&app.as_user("ada"), name, 10, "")
            .await
            .expect_err("html is denied");

        let (_, key, _) = only_problem(&error);
        assert_eq!(key, "asset.upload.typeNotAllowed", "{name}");
    }
}

#[laravel::test]
async fn ac_upload_06_a_size_over_the_limit_is_too_large() {
    let app = ux().await;

    let error = ticket(&app.as_user("ada"), "big.mp4", 52_428_801, "")
        .await
        .expect_err("one byte over the limit");

    let (path, key, args) = only_problem(&error);
    assert_eq!(path, "size");
    assert_eq!(key, "asset.upload.tooLarge");
    assert_eq!(args, json!({ "max_bytes": 52_428_800 }));
}

#[laravel::test]
async fn ac_upload_07_a_size_at_the_limit_is_accepted() {
    let app = ux().await;

    let answer = ticket(&app.as_user("ada"), "big.mp4", 52_428_800, "")
        .await
        .expect("exactly the limit");

    assert_eq!(answer["media_type"], "video/mp4", "{answer:#}");
}

#[laravel::test]
async fn ac_upload_08_an_empty_file_is_refused() {
    let app = ux().await;

    let error = ticket(&app.as_user("ada"), "empty.png", 0, "")
        .await
        .expect_err("an empty file");

    let (path, key, _) = only_problem(&error);
    assert_eq!(path, "size");
    assert_eq!(key, "asset.upload.empty");
}

#[laravel::test]
async fn ac_upload_09_an_unknown_folder_is_not_found() {
    let app = ux().await;

    let error = ticket(
        &app.as_user("ada"),
        "quad.png",
        file("quad.png").len(),
        "no-such-folder",
    )
    .await
    .expect_err("no such folder");

    let (path, key, _) = only_problem(&error);
    assert_eq!(path, "folder");
    assert_eq!(key, "asset.folder.notFound");
}

#[laravel::test]
async fn ac_upload_10_the_filename_is_normalized() {
    let app = ux().await;

    let answer = ticket(&app.as_user("ada"), "My Photo (1).PNG", 100, "")
        .await
        .expect("a PNG");

    assert_eq!(answer["filename"], "my-photo-1.png", "{answer:#}");
    assert!(
        answer["key"]
            .as_str()
            .expect("a key")
            .ends_with("/my-photo-1.png")
    );
}

#[laravel::test]
async fn ac_upload_11_the_put_without_a_session_stores_the_bytes() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;

    let response = put(&app, &answer, file("quad.png")).await;

    assert_eq!(response.status, 204, "{}", response.text());
    assert!(response.body.is_empty());
    let key = answer["key"].as_str().expect("a key");
    assert_eq!(bytes_of(&app, key).await, Some(file("quad.png")));
}

#[laravel::test]
async fn ac_upload_12_a_changed_signature_is_refused_and_nothing_is_stored() {
    let app = ux().await;
    let mut answer = ticket_of(&app, "ada", "quad.png", "").await;
    let url = answer["url"].as_str().expect("a URL").to_owned();
    let start = url.find("signature=").expect("a signature") + "signature=".len();
    let end = url[start..].find('&').map_or(url.len(), |at| start + at);
    let last = url[..end].chars().last().expect("a signature");
    let other = if last == '0' { '1' } else { '0' };
    answer["url"] = json!(format!("{}{other}{}", &url[..end - 1], &url[end..]));

    let response = put(&app, &answer, file("quad.png")).await;

    assert_eq!(response.status, 403, "{}", response.text());
    assert_eq!(response.json()["error"]["kind"], "permission_denied");
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn ac_upload_13_the_url_is_accepted_up_to_and_including_its_last_second() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;

    app.clock().set(at("2026-12-01T13:00:00Z"));
    let first = put(&app, &answer, file("quad.png")).await;
    app.clock().set(at("2026-12-01T13:00:01Z"));
    let second = put(&app, &answer, file("quad.png")).await;

    assert_eq!(first.status, 204, "{}", first.text());
    assert_eq!(second.status, 403, "{}", second.text());
    assert_eq!(second.json()["error"]["kind"], "permission_denied");
}

#[laravel::test]
async fn ac_upload_14_another_content_type_is_invalid_input() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;

    let response = put_with(&app, &answer, "image/jpeg", file("quad.png")).await;

    assert_eq!(response.status, 400, "{}", response.text());
    assert_eq!(response.json()["error"]["kind"], "invalid_input");
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn ac_upload_15_a_body_longer_than_announced_is_refused() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let mut bytes = file("quad.png");
    bytes.push(0);

    let response = put(&app, &answer, bytes).await;

    assert_eq!(response.status, 400, "{}", response.text());
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn ac_upload_16_a_jpeg_announced_as_png_is_a_content_mismatch() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "fake.png", "").await;

    let response = put(&app, &answer, file("fake.png")).await;

    assert_eq!(response.status, 422, "{}", response.text());
    let (key, _) = only_problem_of(&response.json());
    assert_eq!(key, "asset.upload.contentMismatch");
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn ac_upload_17_a_fault_on_the_put_answers_its_status_once() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let key = answer["key"].as_str().expect("a key").to_owned();
    app.faults()
        .set(
            "asset.put",
            Fault {
                status: Some(500),
                ..Fault::default()
            },
            1,
        )
        .expect("a fault");

    let first = put(&app, &answer, file("quad.png")).await;
    let stored_after_first = size_of(&app, &key).await;
    let second = put(&app, &answer, file("quad.png")).await;

    assert_eq!(first.status, 500, "{}", first.text());
    assert_eq!(stored_after_first, None);
    assert_eq!(second.status, 204, "{}", second.text());
    assert_eq!(bytes_of(&app, &key).await, Some(file("quad.png")));
}

#[laravel::test]
async fn ac_upload_18_create_asset_finalizes_the_upload_into_an_asset() {
    let app = ux().await;

    let uploaded = uploads(&app, &app.as_user("ada"), "quad.png", "images")
        .await
        .expect("ada uploads quad.png");

    let asset = uploaded.asset();
    assert_eq!(asset["id"], uploaded.ticket["upload"], "{asset:#}");
    assert_eq!(asset["filename"], "quad.png");
    assert_eq!(asset["folder"], "images");
    assert_eq!(asset["kind"], "image");
    assert_eq!(asset["media_type"], "image/png");
    assert_eq!(asset["width"], 800);
    assert_eq!(asset["height"], 600);
    assert_eq!(asset["focal_point"], json!({ "x": 50, "y": 50 }));
    assert_eq!(asset["version"], 1);
    assert_eq!(asset["created_at"], "2026-12-01T12:00:00Z");
    assert_eq!(asset["uploaded_by"]["kind"], "user");
    assert_eq!(asset["uploaded_by"]["user"], uid("user.ada"));
    assert_eq!(asset["uploaded_by"]["name"], "Ada Admin");
    assert_eq!(uploaded.output["renamed_from"], Value::Null);
    assert_eq!(app.database().count("oxleaf_asset_uploads").await, 0);
}

#[laravel::test]
async fn ac_upload_19_create_asset_is_audited_emitted_and_in_the_write_log() {
    let app = ux().await;

    let uploaded = uploads(&app, &app.as_user("ada"), "quad.png", "images")
        .await
        .expect("ada uploads quad.png");

    let page = audit(&app).await;
    assert_eq!(page["total"], 11, "{page:#}");
    let entry = &page["items"][0];
    assert_eq!(entry["code"], "asset_uploaded", "{entry:#}");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], uid("user.ada"));
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["target"]["label"], "quad.png");
    let events: Vec<Value> = app
        .events()
        .iter()
        .filter(|event| event.name() == "AssetCreated")
        .map(ContentEvent::to_json)
        .collect();
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["asset"], uploaded.id());
    assert_eq!(events[0]["filename"], "quad.png");
    assert_eq!(events[0]["folder"], "images");
    assert_eq!(events[0]["kind"], "image");
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "CreateAsset");
    assert_eq!(
        log[0].asset.map(|asset| asset.to_string()).as_deref(),
        Some(uploaded.id())
    );
}

#[laravel::test]
async fn ac_upload_20_another_users_upload_is_not_found() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let response = put(&app, &answer, file("quad.png")).await;
    assert_eq!(response.status, 204, "{}", response.text());

    let error = create_fails(&app, "paula", &answer["upload"]).await;

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    let upload = answer["upload"].as_str().expect("an upload");
    assert_eq!(asset_rows(&app, upload).await, 0);
}

#[laravel::test]
async fn ac_upload_21_an_upload_is_finalized_once() {
    let app = ux().await;
    let uploaded = uploads(&app, &app.as_user("ada"), "quad.png", "")
        .await
        .expect("ada uploads quad.png");

    let error = create_fails(&app, "ada", &uploaded.ticket["upload"]).await;

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    assert_eq!(asset_list(&app, json!({})).await["total"], 6);
}

#[laravel::test]
async fn ac_upload_22_an_upload_without_its_put_is_missing() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;

    let error = create_fails(&app, "ada", &answer["upload"]).await;

    let (path, key, _) = only_problem(&error);
    assert_eq!(path, "upload");
    assert_eq!(key, "asset.upload.missing");
}

#[laravel::test]
async fn ac_upload_23_an_expired_upload_is_not_found() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let response = put(&app, &answer, file("quad.png")).await;
    assert_eq!(response.status, 204, "{}", response.text());

    app.clock().set(at("2026-12-02T12:00:00Z"));
    let error = create_fails(&app, "ada", &answer["upload"]).await;

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

#[laravel::test]
async fn ac_upload_25_a_half_written_object_is_a_size_mismatch_and_deleted() {
    let app = ux_with_fake_disk().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let key = answer["key"].as_str().expect("a key").to_owned();
    let bytes = file("quad.png");
    write_on_disk(&app, &key, bytes[..bytes.len() / 2].to_vec()).await;

    let error = create_fails(&app, "ada", &answer["upload"]).await;

    let (_, problem, _) = only_problem(&error);
    assert_eq!(problem, "asset.upload.sizeMismatch");
    assert_eq!(size_of(&app, &key).await, None);
    let upload = answer["upload"].as_str().expect("an upload");
    assert_eq!(asset_rows(&app, upload).await, 0);
}

#[laravel::test]
async fn ac_upload_26_html_written_behind_the_endpoint_is_refused_and_deleted() {
    let app = ux_with_fake_disk().await;
    let answer = ticket_of(&app, "ada", "fake.jpg", "").await;
    let key = answer["key"].as_str().expect("a key").to_owned();
    write_on_disk(&app, &key, file("fake.jpg")).await;

    let error = create_fails(&app, "ada", &answer["upload"]).await;

    let (_, problem, _) = only_problem(&error);
    assert_eq!(problem, "asset.upload.typeNotAllowed");
    assert_eq!(size_of(&app, &key).await, None);
}

#[laravel::test]
async fn ac_upload_27_a_jpeg_written_as_png_behind_the_endpoint_leaves_no_derivative() {
    let app = ux_with_fake_disk().await;
    let answer = ticket_of(&app, "ada", "fake.png", "").await;
    let key = answer["key"].as_str().expect("a key").to_owned();
    let upload = answer["upload"].as_str().expect("an upload").to_owned();
    write_on_disk(&app, &key, file("fake.png")).await;

    let error = create_fails(&app, "ada", &answer["upload"]).await;

    let (_, problem, _) = only_problem(&error);
    assert_eq!(problem, "asset.upload.contentMismatch");
    assert_eq!(size_of(&app, &key).await, None);
    assert!(derivative_rows(&app, &upload).await.is_empty());
    let puts: Vec<_> = app
        .asset_faults()
        .operations()
        .into_iter()
        .filter(|(op, _)| *op == oxleaf::asset::testing::DiskOp::Put)
        .collect();
    assert!(puts.is_empty(), "{puts:?}");
}

#[laravel::test]
async fn ac_upload_28_an_svg_is_a_plain_image_without_derivatives() {
    let app = ux().await;

    let uploaded = uploads(&app, &app.as_user("ada"), "plain.svg", "")
        .await
        .expect("ada uploads plain.svg");

    let asset = uploaded.asset();
    assert_eq!(asset["kind"], "image", "{asset:#}");
    assert_eq!(asset["file_type"], "svg");
    assert_eq!(asset["transformable"], false);
    assert_eq!(asset["width"], 120);
    assert_eq!(asset["height"], 80);
    assert!(derivative_rows(&app, uploaded.id()).await.is_empty());
}

#[laravel::test]
async fn ac_upload_29_svgs_with_active_content_are_refused_by_the_endpoint() {
    let app = ux().await;

    for name in ["script.svg", "onload.svg", "external.svg", "entity.svg"] {
        let answer = ticket_of(&app, "ada", name, "").await;

        let response = put(&app, &answer, file(name)).await;

        assert_eq!(response.status, 422, "{name}: {}", response.text());
        let (key, _) = only_problem_of(&response.json());
        assert_eq!(key, "asset.upload.unsafeSvg", "{name}");
        assert_eq!(
            size_of(&app, answer["key"].as_str().expect("a key")).await,
            None,
            "{name}"
        );
    }
    assert_eq!(asset_list(&app, json!({})).await["total"], 5);
}

#[laravel::test]
async fn ac_upload_30_a_gif_is_its_own_thumbnail_and_never_transformed() {
    let app = ux().await;

    let uploaded = uploads(&app, &app.as_user("ada"), "anim.gif", "")
        .await
        .expect("ada uploads anim.gif");

    let asset = uploaded.asset();
    assert_eq!(asset["kind"], "image", "{asset:#}");
    assert_eq!(asset["transformable"], false);
    assert_eq!(asset["width"], 100);
    assert_eq!(asset["height"], 100);
    assert!(asset["url"].is_string());
    assert_eq!(asset["thumbnail_url"], asset["url"]);
    assert!(derivative_rows(&app, uploaded.id()).await.is_empty());
}

#[laravel::test]
async fn ac_upload_31_a_header_over_the_pixel_limit_is_refused_before_decoding() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "huge.png", "").await;

    let response = put(&app, &answer, file("huge.png")).await;

    assert_eq!(response.status, 422, "{}", response.text());
    let (key, args) = only_problem_of(&response.json());
    assert_eq!(key, "asset.upload.tooManyPixels");
    assert_eq!(args, json!({ "max": 50 }));
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn ac_upload_32_a_cut_off_jpeg_is_unreadable() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "broken.jpg", "").await;

    let response = put(&app, &answer, file("broken.jpg")).await;

    assert_eq!(response.status, 422, "{}", response.text());
    let (key, _) = only_problem_of(&response.json());
    assert_eq!(key, "asset.upload.unreadableImage");
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn ac_upload_33_the_exif_orientation_swaps_width_and_height() {
    let app = ux().await;

    let uploaded = uploads(&app, &app.as_user("ada"), "rotated.jpg", "")
        .await
        .expect("ada uploads rotated.jpg");

    assert_eq!(uploaded.asset()["width"], 400, "{:#}", uploaded.asset());
    assert_eq!(uploaded.asset()["height"], 600);
}

#[laravel::test]
async fn ac_upload_34_the_original_is_stored_byte_for_byte_with_its_checksum() {
    let app = ux().await;

    let uploaded = uploads(&app, &app.as_user("ada"), "gps.jpg", "")
        .await
        .expect("ada uploads gps.jpg");

    let key = uploaded.ticket["key"].as_str().expect("a key");
    let stored = bytes_of(&app, key).await.expect("the original");
    assert_eq!(stored, file("gps.jpg"));
    let rows = app
        .database()
        .query(
            "SELECT checksum FROM oxleaf_assets WHERE id = $1",
            &[json!(uploaded.id())],
        )
        .await;
    let expected: String = Sha256::digest(&stored)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(rows[0]["checksum"], expected);
}

#[laravel::test]
async fn ac_upload_35_a_taken_name_gets_the_next_suffix_and_keeps_its_storage_name() {
    let app = ux().await;
    let ada = app.as_user("ada");

    let first = uploads_as(&app, &ada, "quad.jpg", "hero-mountains.jpg", "images")
        .await
        .expect("the first upload");
    let second = uploads_as(&app, &ada, "quad.jpg", "hero-mountains.jpg", "images")
        .await
        .expect("the second upload");

    assert_eq!(first.asset()["filename"], "hero-mountains-1.jpg");
    assert_eq!(second.asset()["filename"], "hero-mountains-2.jpg");
    for uploaded in [&first, &second] {
        assert_eq!(uploaded.output["renamed_from"], "hero-mountains.jpg");
        for original in [
            uploaded.ticket["key"].as_str().expect("a key"),
            uploaded.asset()["url"].as_str().expect("a URL"),
        ] {
            assert!(original.ends_with("/hero-mountains.jpg"), "{original}");
        }
    }
}

#[laravel::test]
async fn ac_upload_37_the_sweep_removes_an_expired_upload_silently() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let response = put(&app, &answer, file("quad.png")).await;
    assert_eq!(response.status, 204, "{}", response.text());
    let key = answer["key"].as_str().expect("a key").to_owned();

    app.clock().set(at("2026-12-02T12:00:00Z"));
    app.run_scheduler().await;

    assert_eq!(app.database().count("oxleaf_asset_uploads").await, 0);
    assert_eq!(size_of(&app, &key).await, None);
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert_eq!(audit(&app).await["total"], 10);
}

#[laravel::test]
async fn a_request_after_sleep_sweeps_expired_uploads_without_a_scheduler_tick() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    assert_eq!(put(&app, &answer, file("quad.png")).await.status, 204);
    let key = answer["key"].as_str().expect("a key").to_owned();
    for (time, remaining) in [("2026-12-01T12:05:00Z", 1), ("2026-12-02T12:17:42Z", 0)] {
        app.clock().set(at(time));
        let response = app.request("GET", "/about").site("demo-en").send().await;
        assert_eq!(response.status, 200, "{}", response.text());
        assert_eq!(
            app.database().count("oxleaf_asset_uploads").await,
            remaining
        );
    }
    assert_eq!(size_of(&app, &key).await, None);
}

#[laravel::test]
async fn ac_upload_38_the_sweep_keeps_an_upload_until_it_expires() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let response = put(&app, &answer, file("quad.png")).await;
    assert_eq!(response.status, 204, "{}", response.text());
    let key = answer["key"].as_str().expect("a key").to_owned();

    app.clock().set(at("2026-12-02T11:59:59Z"));
    app.run_scheduler().await;

    assert_eq!(app.database().count("oxleaf_asset_uploads").await, 1);
    assert_eq!(
        size_of(&app, &key).await,
        Some(file("quad.png").len() as u64)
    );
}

#[laravel::test]
async fn ac_upload_39_a_custom_type_with_a_signature_is_a_plain_document() {
    let app = asset_lab::builder().build().await;

    let uploaded = uploads(&app, &app.as_user("uma"), "report.docx", "")
        .await
        .expect("uma uploads report.docx");

    let asset = uploaded.asset();
    assert_eq!(asset["kind"], "document", "{asset:#}");
    assert_eq!(asset["file_type"], "docx");
    assert_eq!(
        asset["media_type"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
    assert_eq!(asset["transformable"], false);
    assert_eq!(asset["width"], Value::Null);
    assert_eq!(asset["height"], Value::Null);
}

#[laravel::test]
async fn ac_upload_40_avif_is_not_allowed_by_default() {
    let app = ux().await;

    let error = ticket(&app.as_user("ada"), "photo.avif", 32, "")
        .await
        .expect_err("avif is not a default type");

    let (_, key, _) = only_problem(&error);
    assert_eq!(key, "asset.upload.typeNotAllowed");
}

#[laravel::test]
async fn ac_upload_41_an_allowed_avif_is_a_plain_image_without_derivatives() {
    let app = asset_lab::builder().build().await;

    let uploaded = uploads(&app, &app.as_user("uma"), "tiny.avif", "")
        .await
        .expect("uma uploads tiny.avif");

    let asset = uploaded.asset();
    assert_eq!(asset["kind"], "image", "{asset:#}");
    assert_eq!(asset["file_type"], "avif");
    assert_eq!(asset["transformable"], false);
    assert_eq!(asset["width"], Value::Null);
    assert_eq!(asset["height"], Value::Null);
    assert!(derivative_rows(&app, uploaded.id()).await.is_empty());
}

/// The JSON of the one line a command wrote.
fn one_json_line(text: &str) -> Value {
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "one line: {text:?}");
    serde_json::from_str(lines[0]).unwrap_or_else(|error| panic!("{error}: {text:?}"))
}

#[laravel::test]
async fn ac_upload_42_finalizing_recreates_a_folder_deleted_after_the_upload_was_asked_for() {
    let app = ux().await;
    let ada = app.as_user("ada");
    ada.dispatch_json("folder_create", json!({ "folder": "press" }))
        .await
        .expect("ada creates press");
    let answer = ticket_of(&app, "ada", "quad.png", "press").await;
    let response = put(&app, &answer, file("quad.png")).await;
    assert_eq!(response.status, 204, "{}", response.text());
    ada.dispatch_json("folder_delete", json!({ "folder": "press" }))
        .await
        .expect("ada deletes the empty folder press");

    let created = ada
        .dispatch_json("asset_create", json!({ "upload": answer["upload"] }))
        .await
        .expect("CreateAsset succeeds");

    assert_eq!(created["asset"]["folder"], "press", "{created:#}");
    let listing = ada
        .read_json("folder_list", json!({}))
        .await
        .expect("folder_list");
    assert!(
        listing["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["path"] == "press"),
        "{listing:#}"
    );
}

#[laravel::test]
async fn ac_upload_43_the_cli_uploads_a_local_file_into_a_folder() {
    let app = ux().await;
    let directory = app.asset_root().join("cli-files");
    std::fs::create_dir_all(&directory).expect("a directory");
    let path = directory.join("quad.png");
    std::fs::write(&path, file("quad.png")).expect("the local copy");

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:asset:create",
            "--as",
            "ada@oxleaf.test",
            "--file",
            &path.display().to_string(),
            "--folder",
            "images",
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let page = asset_list(&app, json!({ "folder": "images" })).await;
    let names: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["filename"].as_str().expect("a filename"))
        .collect();
    assert!(names.contains(&"quad.png"), "{names:?}");
    let entry = &audit(&app).await["items"][0];
    assert_eq!(entry["code"], "asset_uploaded", "{entry:#}");
    assert_eq!(entry["source"], "cli");
}

#[laravel::test]
async fn ac_upload_44_the_cli_refuses_an_html_file_with_exit_7() {
    let app = ux().await;
    let directory = app.asset_root().join("cli-files");
    std::fs::create_dir_all(&directory).expect("a directory");
    let path = directory.join("notes.html");
    std::fs::write(&path, file("notes.html")).expect("the local file");

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:asset:create",
            "--as",
            "ada@oxleaf.test",
            "--file",
            &path.display().to_string(),
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 7, "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "validation_failed", "{error}");
    assert_eq!(
        error["error"]["problems"][0]["key"],
        "asset.upload.typeNotAllowed"
    );
    assert_eq!(asset_list(&app, json!({})).await["total"], 5);
}

#[laravel::test]
async fn ac_upload_45_an_agent_token_uploads_and_is_named_as_the_uploader() {
    let app = ux().await;
    let agent = app.as_token("token.contentAgent");

    let uploaded = uploads(&app, &agent, "quad.png", "")
        .await
        .expect("the token holds assets.upload");

    assert_eq!(
        uploaded.asset()["uploaded_by"]["kind"],
        "token",
        "{:#}",
        uploaded.asset()
    );
    assert_eq!(
        uploaded.asset()["uploaded_by"]["token"],
        uid("token.contentAgent")
    );
    assert_eq!(audit(&app).await["items"][0]["actor"]["kind"], "token");
}

#[laravel::test]
async fn ac_upload_46_the_route_has_its_own_body_limit() {
    let app = ux().await;
    let ada = app.as_user("ada");
    let big = ticket(&ada, "big.mp4", 3_145_728, "")
        .await
        .expect("big.mp4");
    let small = ticket(&ada, "small.mp4", 32, "").await.expect("small.mp4");
    let mut bytes = file("clip.mp4");
    bytes.resize(3_145_728, 0);

    let first = put(&app, &big, bytes).await;
    let (host, path) = host_and_path(small["url"].as_str().expect("a URL"));
    let second = app
        .request("PUT", &path)
        .host(&host)
        .body("video/mp4", file("clip.mp4"))
        .header("content-length", "52428801")
        .send()
        .await;

    assert_eq!(first.status, 204, "{}", first.text());
    assert_eq!(second.status, 413, "{}", second.text());
    assert_eq!(
        size_of(&app, small["key"].as_str().expect("a key")).await,
        None
    );
}

// What the ACs stand on (no AC ID).

#[laravel::test]
async fn a_second_put_replaces_the_object_and_a_put_after_finalizing_is_not_found() {
    let app = ux().await;
    let ada = app.as_user("ada");
    let answer = ticket(&ada, "clip.mp4", 64, "").await.expect("clip.mp4");
    let key = answer["key"].as_str().expect("a key").to_owned();
    let mut zeros = file("clip.mp4");
    zeros.resize(64, 0);
    let mut ones = file("clip.mp4");
    ones.resize(64, 1);

    assert_eq!(put(&app, &answer, zeros).await.status, 204);
    assert_eq!(put(&app, &answer, ones.clone()).await.status, 204);
    assert_eq!(bytes_of(&app, &key).await, Some(ones.clone()));
    ada.dispatch_json("asset_create", json!({ "upload": answer["upload"] }))
        .await
        .expect("finalized");
    let after = put(&app, &answer, ones).await;

    assert_eq!(after.status, 404, "{}", after.text());
    assert_eq!(after.json()["error"]["kind"], "not_found");
}

#[laravel::test]
async fn a_put_without_a_signature_or_a_length_is_refused() {
    let app = ux().await;
    let answer = ticket_of(&app, "ada", "quad.png", "").await;
    let (host, path) = host_and_path(answer["url"].as_str().expect("a URL"));
    let unsigned = path.split_once('?').expect("a query").0.to_owned();

    let without_signature = app
        .request("PUT", &unsigned)
        .host(&host)
        .body("image/png", file("quad.png"))
        .send()
        .await;
    let without_length = app
        .request("PUT", &path)
        .host(&host)
        .body("image/png", file("quad.png"))
        .without_content_length()
        .send()
        .await;

    assert_eq!(
        without_signature.status,
        403,
        "{}",
        without_signature.text()
    );
    assert_eq!(without_length.status, 400, "{}", without_length.text());
    assert_eq!(
        size_of(&app, answer["key"].as_str().expect("a key")).await,
        None
    );
}

#[laravel::test]
async fn stage_upload_checks_validates_and_stores_the_bytes_for_create_asset() {
    let app = ux().await;
    let ada = app.as_user("ada").principal().clone();

    let refused = app
        .scope(async || {
            oxleaf::asset::stage_upload(&ada, "fake.png", "", file("fake.png").into()).await
        })
        .await
        .expect_err("a JPEG named .png");
    let staged = app
        .scope(async || {
            oxleaf::asset::stage_upload(&ada, "Quad.PNG", "images", file("quad.png").into()).await
        })
        .await
        .expect("a PNG");
    let created = app
        .as_user("ada")
        .dispatch_json("asset_create", json!({ "upload": staged }))
        .await
        .expect("finalized");

    assert_eq!(only_problem(&refused).1, "asset.upload.contentMismatch");
    assert_eq!(created["asset"]["filename"], "quad.png", "{created:#}");
    assert_eq!(created["asset"]["folder"], "images");
}

#[laravel::test]
async fn the_sweep_is_a_job_of_the_runner_with_a_framework_task_of_its_own() {
    let app = ux().await;

    let jobs = app
        .resolve::<oxleaf::editorial::SchedulerRunner>()
        .job_names();

    assert!(jobs.contains(&"uploads.sweep"), "{jobs:?}");
}

#[laravel::test]
async fn create_asset_and_upload_url_are_in_the_registries_with_their_meta() {
    let app = ux().await;
    let actions = app.resolve::<oxleaf::action::ActionRegistry>();
    let reads = app.resolve::<oxleaf::action::ReadRegistry>();

    let create = actions.get("asset_create").expect("registered");
    let upload_url = reads.get("upload_url").expect("registered");

    let meta = &create.meta;
    assert_eq!(
        (meta.name, meta.audit_code, meta.event),
        ("CreateAsset", "asset_uploaded", "AssetCreated")
    );
    assert_eq!(
        meta.needs,
        [oxleaf::action::Permission::Capability(
            oxleaf::auth::Capability::AssetsUpload
        )]
    );
    assert_eq!(
        [meta.user_only, meta.cli, meta.mcp, meta.destructive],
        [false, true, false, false]
    );
    assert_eq!(create.input_schema["required"], json!(["upload"]));
    assert_eq!(
        create.input_schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .collect::<Vec<_>>(),
        ["upload"]
    );
    assert_eq!([upload_url.meta.cli, upload_url.meta.mcp], [true, false]);
    let mut required: Vec<&str> = upload_url.input_schema["required"]
        .as_array()
        .expect("required")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    required.sort_unstable();
    assert_eq!(required, ["filename", "size"]);
    assert!(upload_url.input_schema["properties"]["folder"].is_object());
}

#[laravel::test]
async fn the_help_of_asset_create_names_the_file_options() {
    let app = ux().await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:asset:create", "--help"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    for text in [
        "asset_create",
        "--upload",
        "--file",
        "--folder",
        "--filename",
    ] {
        assert!(output.stdout.contains(text), "{text}: {}", output.stdout);
    }
}

#[laravel::test]
async fn the_cli_refuses_a_file_that_cannot_be_read() {
    let app = ux().await;
    let missing = app.asset_root().join("no-such-file.png");

    let unreadable = app
        .bin("starter")
        .args(&[
            "oxleaf:asset:create",
            "--as",
            "ada@oxleaf.test",
            "--file",
            &missing.display().to_string(),
        ])
        .run()
        .await;

    assert_eq!(unreadable.exit_code, 2, "{unreadable:?}");
    let error = one_json_line(&unreadable.stderr);
    assert_eq!(error["error"]["kind"], "invalid_input", "{error}");
    assert_eq!(error["error"]["issues"][0]["pointer"], "/file");
    assert_eq!(asset_list(&app, json!({})).await["total"], 5);
}

#[laravel::test]
async fn ac_upload_36_a_name_of_a_trashed_asset_is_free() {
    let app = ux().await;
    let ada = app.as_user("ada");

    let uploaded =
        crate::assets_support::uploads_as(&app, &ada, "quad.jpg", "old-banner.jpg", "images")
            .await
            .expect("ada uploads under the trashed banner's name");

    assert_eq!(uploaded.asset()["filename"], "old-banner.jpg");
    assert_eq!(uploaded.output["renamed_from"], Value::Null);
}

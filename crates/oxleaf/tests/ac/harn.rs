//! HARN: the test kit (docs/spec/harness.md 3.6, 4.4 and 13).
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test the kit
//! itself; they carry no AC ID and run on both databases like every other test.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use laravel::time::Timestamp;
use oxleaf::action::{Principal, Source};
use oxleaf::clock::Clock;
use oxleaf::id::UserId;
use oxleaf::testing::{
    Db, FIXTURE_NOW, Fixture, TestApp, TestAppBuilder, current_db, fixture_id, framework_execute,
};
use serde_json::{Value, json};

use crate::schemas::harness_mini;

/// Set in a process that a test of this file started: it names what that process has to do.
const CHILD_ROLE: &str = "OXLEAF_KIT_CHILD";

/// The migrations every app's database has run: the six of docs/spec/storage.md 3.10 and the
/// six of docs/spec/editorial-access.md (block `30`): the four user tables of 11.1, the audit log
/// of 14.2 and the agent tokens of 13.1.
const OXLEAF_MIGRATIONS: u64 = 12;

/// The repository root: two directories above this crate.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/oxleaf lies two directories below the workspace root")
        .to_path_buf()
}

/// Whether this process is the child with the given role.
fn is_child(role: &str) -> bool {
    std::env::var(CHILD_ROLE).is_ok_and(|value| value == role)
}

/// Runs one test of this binary again, alone, in a process of its own. `environment` sets
/// (`Some`) or removes (`None`) variables for that process.
fn rerun(test: &str, role: &str, environment: &[(&str, Option<&str>)]) -> Output {
    let mut command = Command::new(std::env::current_exe().expect("the test executable"));
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ROLE, role);
    for (name, value) in environment {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command.output().expect("the test executable starts again")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn at(text: &str) -> Timestamp {
    text.parse().expect("an RFC 3339 time")
}

// --- ACs ---------------------------------------------------------------------------------------

#[laravel::test]
async fn ac_harn_16_an_app_runs_on_the_database_of_the_process_at_a_supported_version() {
    let app = harness_mini::builder().build().await;

    let named = match std::env::var("OXLEAF_TEST_DB").as_deref() {
        Ok("postgres") => Db::Postgres,
        Ok("sqlite") | Err(_) => Db::Sqlite,
        Ok(other) => panic!("OXLEAF_TEST_DB is {other:?}"),
    };
    assert_eq!(app.db(), named);
    match app.db() {
        Db::Sqlite => {
            let rows = app
                .database()
                .query("SELECT sqlite_version() AS version", &[])
                .await;
            let version = rows[0]["version"].as_str().expect("a version");
            let mut parts = version
                .split('.')
                .map(|part| part.parse::<u32>().expect("a number"));
            let (major, minor) = (parts.next().expect("major"), parts.next().expect("minor"));
            assert!((major, minor) >= (3, 35), "SQLite {version}");

            // An FTS5 table in a scratch transaction, rolled back.
            let mut tx = app.storage().begin().await.expect("a transaction");
            framework_execute(
                &mut tx,
                "CREATE VIRTUAL TABLE harn_scratch USING fts5(body)",
                &[],
            )
            .await;
            let inserted = framework_execute(
                &mut tx,
                "INSERT INTO harn_scratch (body) VALUES ($1)",
                &[json!("scratch")],
            )
            .await;
            assert_eq!(inserted, 1);
            tx.rollback()
                .await
                .expect("the scratch transaction rolls back");
            let left = app
                .database()
                .query(
                    "SELECT name FROM sqlite_master WHERE name = $1",
                    &[json!("harn_scratch")],
                )
                .await;
            assert!(left.is_empty(), "{left:?}");
        }
        Db::Postgres => {
            let rows = app
                .database()
                .query(
                    "SELECT current_setting('server_version_num')::integer AS version",
                    &[],
                )
                .await;
            let version = rows[0]["version"].as_i64().expect("a number");
            assert!(version >= 140_000, "server_version_num {version}");
        }
    }
}

#[laravel::test]
async fn ac_harn_18_a_postgres_database_is_dropped_with_the_last_handle() {
    oxleaf::testing::skip_unless_db!(Db::Postgres);
    use laravel::db::sqlx::{self, Connection as _};

    let app = harness_mini::builder().build().await;
    let name = database_name(&app).await;
    assert!(name.starts_with("oxleaf_t_"), "{name}");

    drop(app);

    let maintenance = std::env::var("OXLEAF_TEST_PG_URL").expect("the cluster's URL");
    let mut connection = sqlx::postgres::PgConnection::connect(&maintenance)
        .await
        .expect("the maintenance database answers");
    let found: Option<i32> = sqlx::query_scalar("SELECT 1 FROM pg_database WHERE datname = $1")
        .bind(&name)
        .fetch_optional(&mut connection)
        .await
        .expect("the databases are listed");
    let _ = connection.close().await;
    assert_eq!(found, None, "{name} is still there");
}

#[laravel::test]
async fn ac_harn_19_the_sqlite_file_and_the_asset_directory_go_with_the_last_handle() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = harness_mini::builder().build().await;
    let file = PathBuf::from(database_name(&app).await);
    let assets = app.asset_root().to_path_buf();
    let harness = workspace_root().join("target/harness");
    assert!(file.starts_with(&harness), "{}", file.display());
    assert!(assets.starts_with(&harness), "{}", assets.display());
    assert!(file.is_file(), "{}", file.display());
    assert!(assets.is_dir(), "{}", assets.display());

    drop(app);

    assert!(!file.exists(), "{} is still there", file.display());
    assert!(!assets.exists(), "{} is still there", assets.display());
}

#[laravel::test]
async fn ac_harn_26_a_request_handler_reads_the_app_clock_the_test_moves() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .route("GET", "/clock", 200, "")
        .build()
        .await;
    let now = async || {
        let response = app.request("GET", "/clock").send().await;
        assert_eq!(response.status, 200, "{}", response.text());
        response.header("oxleaf-test-now").map(str::to_owned)
    };

    assert_eq!(now().await.as_deref(), Some("2026-12-01T12:00:00Z"));
    app.clock().advance(Duration::from_secs(90));
    assert_eq!(now().await.as_deref(), Some("2026-12-01T12:01:30Z"));
}

#[laravel::test]
async fn ac_harn_27_the_test_clock_starts_at_oxleaf_test_now_in_whole_milliseconds() {
    let app = harness_mini::builder()
        .env("OXLEAF_TEST_NOW", "2027-01-05T08:30:00.123456Z")
        .build()
        .await;

    let now = app.clock().now();

    assert_eq!(now, at("2027-01-05T08:30:00.123Z"));
    assert_eq!(now.to_string(), "2027-01-05T08:30:00.123Z");
    // The container's clock is the same one.
    assert_eq!(
        app.resolve::<dyn Clock>().now(),
        at("2027-01-05T08:30:00.123Z")
    );
}

#[laravel::test]
async fn ac_harn_30_outside_test_mode_the_container_holds_the_system_clock() {
    let app = harness_mini::builder()
        .env("OXLEAF_TEST_MODE", "0")
        .build()
        .await;
    let clock = app.resolve::<dyn Clock>();

    let first = clock.now();
    std::thread::sleep(Duration::from_millis(20));
    let second = clock.now();

    assert!(second > first, "{second} is not later than {first}");
}

#[laravel::test]
async fn ac_harn_67_the_kit_clock_moves_the_framework_clock_with_oxleafs() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .routing(|routing| {
            routing.routes(|router| {
                router.get("/times", || async {
                    format!("{} {}", laravel::now().timestamp(), oxleaf::clock::now())
                });
            });
        })
        .build()
        .await;
    let times = async || {
        let response = app.request("GET", "/times").send().await;
        assert_eq!(response.status, 200, "{}", response.text());
        response.text()
    };

    // Building the app traveled the framework clock to the test clock's start.
    assert_eq!(times().await, "2026-12-01T12:00:00Z 2026-12-01T12:00:00Z");
    app.clock().advance(Duration::from_secs(90));
    assert_eq!(times().await, "2026-12-01T12:01:30Z 2026-12-01T12:01:30Z");
}

#[laravel::test]
async fn ac_harn_68_outside_test_mode_the_container_clock_follows_framework_time_travel() {
    let app = harness_mini::builder()
        .env("OXLEAF_TEST_MODE", "0")
        .build()
        .await;

    app.app().travel_to(at("2030-01-01T00:00:00Z"));
    let clock = app.resolve::<dyn Clock>();
    let now = app.app().scope(async || clock.now()).await;

    assert_eq!(now, at("2030-01-01T00:00:00Z"));
}

#[laravel::test]
async fn ac_harn_69_the_framework_request_builder_and_assertions_work_on_a_kit_app() {
    use laravel::testing::{InteractsWithDatabase as _, MakesHttpRequests as _};

    let app = TestApp::fixture(Fixture::Ux).await;

    app.app().get("/up").await.assert_ok();
    app.app().assert_database_count("oxleaf_leaves", 44).await;
}

#[laravel::test]
async fn the_kit_clock_and_the_seed_writer_set_the_framework_clock_too() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let framework_now = || async { app.app().scope(async || laravel::now().timestamp()).await };

    app.clock().set(at("2026-12-03T10:00:00.250Z"));
    assert_eq!(framework_now().await, at("2026-12-03T10:00:00.250Z"));
    assert_eq!(app.clock().now(), at("2026-12-03T10:00:00.250Z"));

    app.seed().at("2026-12-05T08:00:00Z");
    assert_eq!(framework_now().await, at("2026-12-05T08:00:00Z"));
    assert_eq!(app.clock().now(), at("2026-12-05T08:00:00Z"));
}

#[laravel::test]
async fn ac_harn_21_an_unknown_test_database_panics() {
    if is_child("build") {
        // Given a process started with OXLEAF_TEST_DB=mysql: this one.
        eprintln!("child: calling build");
        let _app = TestApp::builder().build().await;
        eprintln!("child: build returned");
        return;
    }

    let child = rerun(
        "harn::ac_harn_21_an_unknown_test_database_panics",
        "build",
        &[("OXLEAF_TEST_DB", Some("mysql"))],
    );
    let stderr = text(&child.stderr);

    assert!(!child.status.success(), "the child passed:\n{stderr}");
    assert!(stderr.contains("child: calling build"), "{stderr}");
    assert!(stderr.contains("panicked at"), "{stderr}");
    assert!(
        stderr.contains(r#"OXLEAF_TEST_DB must be "sqlite" or "postgres""#),
        "{stderr}"
    );
    assert!(!stderr.contains("child: build returned"), "{stderr}");
}

#[laravel::test]
async fn ac_harn_28_an_unparsable_test_now_is_a_boot_failure() {
    let failure = harness_mini::builder()
        .env("OXLEAF_TEST_NOW", "yesterday")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    // The framework's environment error (starter-hosting.md 8.2).
    assert!(
        failure.message.contains("OXLEAF_TEST_NOW"),
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains("RFC 3339 UTC time"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_harn_36_a_site_origin_that_is_not_http_is_a_site_error() {
    let failure = harness_mini::builder()
        .env("OXLEAF_SITE_LAB_EN_URL", "ftp://lab.test")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure
            .site_errors
            .iter()
            .any(|error| error.site.as_deref() == Some("lab-en")),
        "{:#?}",
        failure.site_errors
    );
}

#[test]
fn ac_harn_64_outcome_reads_what_the_harness_prints() {
    /// What `pnpm harness outcome` prints for the arguments; `None` for `not recorded`.
    fn harness(arguments: &[&str]) -> Option<String> {
        let output = Command::new("pnpm")
            .args(["--silent", "harness", "outcome"])
            .args(arguments)
            .current_dir(workspace_root())
            .env("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0")
            .output()
            .expect("pnpm starts");
        let printed = text(&output.stdout).trim_end().to_owned();
        match output.status.code() {
            Some(0) => Some(printed),
            Some(1) if printed == "not recorded" => None,
            code => panic!(
                "pnpm harness outcome {arguments:?} exited with {code:?}: {printed}\n{}",
                text(&output.stderr)
            ),
        }
    }

    assert_eq!(
        oxleaf::testing::outcome("inertia-dual", None),
        harness(&["inertia-dual"])
    );
    assert_eq!(
        oxleaf::testing::outcome("image-formats", Some("avif")),
        harness(&["image-formats", "avif"])
    );
}

// --- The kit itself ----------------------------------------------------------------------------

#[laravel::test]
async fn a_seed_user_is_provisioned_and_a_test_acts_as_it_by_any_of_its_names() {
    let app = harness_mini::builder().build().await;
    let uma = UserId::from_uuid(fixture_id("user.uma")).expect("never nil");

    assert_eq!(app.id("user.uma"), uma.as_uuid());
    let rows = app
        .database()
        .query(
            "SELECT id, name, email, email_key, admin_language, theme, status, version, \
             created_at, updated_at, last_sign_in_at, updated_by_kind, updated_by_user_id, \
             password_hash FROM oxleaf_users",
            &[],
        )
        .await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row["id"], json!(uma.to_string()));
    assert_eq!(row["name"], json!("Uma Lab"));
    assert_eq!(row["email"], json!("uma@lab.test"));
    assert_eq!(row["email_key"], json!("uma@lab.test"));
    assert_eq!(row["admin_language"], json!("en"));
    assert_eq!(row["theme"], json!("system"));
    assert_eq!(row["status"], json!("active"));
    assert_eq!(row["version"], json!(1));
    assert_eq!(row["created_at"], json!("2026-12-01T12:00:00.000Z"));
    assert_eq!(row["updated_at"], json!("2026-12-01T12:00:00.000Z"));
    assert_eq!(row["last_sign_in_at"], Value::Null);
    assert_eq!(row["updated_by_kind"], json!("system"));
    assert_eq!(row["updated_by_user_id"], Value::Null);
    let hash = row["password_hash"].as_str().expect("a hash");
    assert!(
        hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "{hash}"
    );
    assert!(!hash.contains(oxleaf::testing::FIXTURE_PASSWORD));

    let assignments = app
        .database()
        .query(
            "SELECT user_id, role, site_group, site, CAST(panels AS TEXT) AS panels, created_at \
             FROM oxleaf_role_assignments",
            &[],
        )
        .await;
    assert_eq!(
        assignments
            .into_iter()
            .map(Value::Object)
            .collect::<Vec<_>>(),
        [json!({
            "user_id": uma.to_string(), "role": "all", "site_group": "lab", "site": null,
            "panels": null, "created_at": "2026-12-01T12:00:00.000Z"
        })]
    );

    for name in ["uma", "Uma Lab", "uma-lab", "UMA@lab.test"] {
        assert_eq!(
            app.as_user(name).principal(),
            &Principal::admin(uma),
            "{name}"
        );
    }
    assert_eq!(
        app.as_user("uma").source(Source::Cli).principal(),
        &Principal::cli_user(uma)
    );
    assert_eq!(
        app.as_principal(Principal::cli_user(uma))
            .principal()
            .source(),
        Source::Cli
    );
}

#[laravel::test]
#[should_panic(expected = "unknown user: nobody")]
async fn acting_as_a_user_the_app_does_not_know_panics() {
    let app = harness_mini::builder().build().await;

    let _ = app.as_user("nobody");
}

#[laravel::test]
async fn the_ux_fixture_holds_the_users_the_invitation_and_the_last_used_sites() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let users = app
        .database()
        .query(
            "SELECT id, name, email, admin_language, status, created_at, last_sign_in_at, \
             version, password_hash IS NULL AS no_password FROM oxleaf_users ORDER BY email_key",
            &[],
        )
        .await;
    let found: Vec<Value> = users
        .iter()
        .map(|row| {
            json!([
                row["name"],
                row["email"],
                row["admin_language"],
                row["status"],
                row["created_at"],
                row["last_sign_in_at"],
                row["version"],
                // A boolean on Postgres, 0 or 1 on SQLite.
                row["no_password"] == json!(true) || row["no_password"] == json!(1),
            ])
        })
        .collect();
    let created = "2026-11-10T08:00:00.000Z";
    let signed_in = "2026-11-30T09:00:00.000Z";
    assert_eq!(
        found,
        [
            json!([
                "Ada Admin",
                "ada@oxleaf.test",
                "en",
                "active",
                created,
                signed_in,
                1,
                false
            ]),
            json!([
                "Bob Brand",
                "bob@oxleaf.test",
                "en",
                "active",
                created,
                signed_in,
                1,
                false
            ]),
            json!([
                "Dirk Deactivated",
                "dirk@oxleaf.test",
                "en",
                "deactivated",
                created,
                "2026-11-01T09:00:00.000Z",
                1,
                false
            ]),
            json!([
                "Eddie Editor",
                "eddie@oxleaf.test",
                "en",
                "active",
                created,
                signed_in,
                1,
                false
            ]),
            json!([
                "Ivy Invited",
                "ivy@oxleaf.test",
                "en",
                "invited",
                "2026-11-30T16:00:00.000Z",
                null,
                1,
                true
            ]),
            json!([
                "Nora News",
                "nora@oxleaf.test",
                "en",
                "active",
                created,
                signed_in,
                1,
                false
            ]),
            json!([
                "Paula Publisher",
                "paula@oxleaf.test",
                "en",
                "active",
                created,
                signed_in,
                1,
                false
            ]),
            json!([
                "Tess Translator",
                "tess@oxleaf.test",
                "nl",
                "active",
                created,
                signed_in,
                1,
                false
            ]),
        ]
    );
    for row in &users {
        let email = row["email"].as_str().expect("an email");
        let fixture_name = email.split('@').next().expect("a local part");
        assert_eq!(
            row["id"],
            json!(fixture_id(&format!("user.{fixture_name}")).to_string())
        );
        assert_eq!(
            app.as_user(fixture_name).principal(),
            &Principal::admin(
                UserId::from_uuid(app.id(&format!("user.{fixture_name}"))).expect("never nil")
            )
        );
    }

    let assignments = app
        .database()
        .query(
            "SELECT u.email AS email, a.role AS role, a.site_group AS site_group, a.site AS site, \
             CAST(a.panels AS TEXT) AS panels FROM oxleaf_role_assignments a \
             JOIN oxleaf_users u ON u.id = a.user_id ORDER BY u.email_key, a.role, a.site_group",
            &[],
        )
        .await;
    let found: Vec<Value> = assignments
        .iter()
        .map(|row| {
            json!([
                row["email"],
                row["role"],
                row["site_group"],
                row["site"],
                row["panels"]
            ])
        })
        .collect();
    assert_eq!(
        found,
        [
            json!(["ada@oxleaf.test", "administrator", "brand-b", null, null]),
            json!(["ada@oxleaf.test", "administrator", "demo", null, null]),
            json!(["bob@oxleaf.test", "publisher", "brand-b", null, null]),
            json!(["dirk@oxleaf.test", "editor", "demo", null, null]),
            json!(["eddie@oxleaf.test", "editor", "demo", null, null]),
            json!(["ivy@oxleaf.test", "editor", "demo", null, null]),
            json!(["nora@oxleaf.test", "editor", "demo", null, "[\"news\"]"]),
            json!(["paula@oxleaf.test", "publisher", "demo", null, null]),
            json!(["tess@oxleaf.test", "translator", "demo", "demo-nl", null]),
            json!(["tess@oxleaf.test", "viewer", "demo", "demo-en", null]),
        ]
    );

    let invitations = app
        .database()
        .query(
            "SELECT user_id, token_hash, created_at, expires_at FROM oxleaf_invitations",
            &[],
        )
        .await;
    assert_eq!(
        invitations
            .into_iter()
            .map(Value::Object)
            .collect::<Vec<_>>(),
        [json!({
            "user_id": fixture_id("user.ivy").to_string(),
            "token_hash": sha256_hex(oxleaf::testing::ux::FIXTURE_IVY_INVITATION_TOKEN),
            "created_at": "2026-11-30T16:00:00.000Z",
            "expires_at": "2026-12-07T16:00:00.000Z",
        })]
    );

    let last_sites = app
        .database()
        .query(
            "SELECT user_id, last_site, CASE WHEN sidebar_collapsed THEN 1 ELSE 0 END AS collapsed, \
             CAST(recent_leaves AS TEXT) AS recent FROM oxleaf_ui_state ORDER BY last_site, user_id",
            &[],
        )
        .await;
    let mut found: Vec<Value> = last_sites
        .into_iter()
        .map(|row| {
            json!([
                row["user_id"],
                row["last_site"],
                row["collapsed"],
                row["recent"]
            ])
        })
        .collect();
    found.sort_by_key(Value::to_string);
    let mut expected = vec![
        json!([fixture_id("user.ada").to_string(), "demo-en", 0, "[]"]),
        json!([fixture_id("user.nora").to_string(), "demo-en", 0, "[]"]),
        json!([fixture_id("user.tess").to_string(), "demo-nl", 0, "[]"]),
    ];
    expected.sort_by_key(Value::to_string);
    assert_eq!(found, expected);

    // The seed ends with the clock at the fixtures' now, and no session exists.
    assert_eq!(app.clock().now(), at(FIXTURE_NOW));
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    assert_eq!(app.database().count("oxleaf_throttles").await, 0);
}

/// The lowercase hex SHA-256 of a text: how a secret is stored (editorial-access.md 11.1).
fn sha256_hex(text: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[laravel::test]
async fn an_app_built_over_a_store_shares_its_asset_directory_until_the_last_holder_drops() {
    let first = harness_mini::builder().build().await;
    let assets = first.asset_root().to_path_buf();
    let hex = database_name(&first).await;
    // The directory carries the hex of the database's name.
    let id = match first.db() {
        Db::Sqlite => Path::new(&hex)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.strip_prefix("t_"))
            .expect("t_<hex>.sqlite")
            .to_owned(),
        Db::Postgres => hex
            .strip_prefix("oxleaf_t_")
            .expect("oxleaf_t_<hex>")
            .to_owned(),
    };
    assert_eq!(
        assets,
        workspace_root().join(format!("target/harness/assets/t_{id}"))
    );

    let store = first.store();
    let second = TestApp::builder()
        .configure(harness_mini::configure)
        .reuse(&store)
        .build()
        .await;
    assert_eq!(second.asset_root(), assets.as_path());
    // The users stay known in the app built over the store.
    assert_eq!(
        second.as_user("uma").principal(),
        first.as_user("uma").principal()
    );

    drop(first);
    drop(second);
    assert!(
        assets.is_dir(),
        "the store still holds {}",
        assets.display()
    );
    drop(store);
    assert!(!assets.exists(), "{} is still there", assets.display());
}

/// The registration of the kit's own tests: one site group with one site, which the kit gives
/// its default origin, and the default role `admin`. An app without a site group does not boot
/// (`site.no_groups`, docs/spec/multisite.md 2.4), nor one in which no role holds `users.manage`
/// (docs/spec/editorial-access.md 12.1).
fn one_site_group(ox: &mut oxleaf::Oxleaf) {
    ox.site_group("kit", |group| {
        group.site("kit-en", |site| site.locale("en"));
    });
    crate::schemas::admin_role(ox);
}

/// An app of the kit's own tests: [`one_site_group`].
fn kit_app() -> TestAppBuilder {
    TestApp::builder().configure(one_site_group)
}

/// The name of the app's database: the file's path on SQLite, the database name on Postgres.
async fn database_name(app: &TestApp) -> String {
    let rows = match app.db() {
        Db::Sqlite => app.database().query("PRAGMA database_list", &[]).await,
        Db::Postgres => {
            app.database()
                .query("SELECT current_database()::text AS file", &[])
                .await
        }
    };
    rows[0]["file"].as_str().expect("a name").to_owned()
}

/// Whether a database still exists, asked through another app (`witness`) on Postgres.
async fn database_exists(witness: &TestApp, db: Db, name: &str) -> bool {
    match db {
        Db::Sqlite => Path::new(name).exists(),
        Db::Postgres => {
            let rows = witness
                .database()
                .query(
                    "SELECT 1 AS found FROM pg_database WHERE datname = $1",
                    &[json!(name)],
                )
                .await;
            !rows.is_empty()
        }
    }
}

#[laravel::test]
async fn an_app_runs_on_the_database_of_the_process_with_the_defaults_of_the_kit() {
    let app = kit_app().build().await;

    assert_eq!(app.db(), current_db());
    // The clock is a test clock at the fixtures' now.
    assert_eq!(format!("{:.0}", app.clock().now()), FIXTURE_NOW);

    let name = database_name(&app).await;
    let harness = workspace_root().join("target/harness");
    match app.db() {
        Db::Sqlite => {
            let file = Path::new(&name);
            assert_eq!(file.parent(), Some(harness.join("db").as_path()), "{name}");
            let file_name = file
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a file name");
            let hex = file_name
                .strip_prefix("t_")
                .and_then(|rest| rest.strip_suffix(".sqlite"))
                .unwrap_or_else(|| panic!("{file_name} is not t_<hex>.sqlite"));
            assert_eq!(hex.len(), 12, "{file_name}");
            assert!(
                hex.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "{file_name}"
            );
        }
        Db::Postgres => {
            let hex = name
                .strip_prefix("oxleaf_t_")
                .unwrap_or_else(|| panic!("{name} does not start with oxleaf_t_"));
            assert_eq!(hex.len(), 12, "{name}");
            assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
        }
    }

    // Every migration ran on the template the database was copied from: the six storage
    // migrations of docs/spec/storage.md 3.10, the four user migrations of
    // docs/spec/editorial-access.md 11.1 and its audit log migration (14.2).
    assert_eq!(app.database().count("migrations").await, OXLEAF_MIGRATIONS);
}

#[laravel::test]
async fn two_apps_in_one_process_are_isolated() {
    let first = kit_app()
        .env("APP_URL", "http://first.localhost:8000")
        .route("GET", "/who", 200, "first")
        .build()
        .await;
    let second = kit_app()
        .env("APP_URL", "http://second.localhost:8000")
        .env("OXLEAF_TEST_NOW", "2027-01-05T08:30:00.123456Z")
        .route("GET", "/who", 200, "second")
        .route("GET", "/only-second", 200, "here")
        .build()
        .await;

    // Each has its own routes and its own environment.
    assert_eq!(first.request("GET", "/who").send().await.text(), "first");
    assert_eq!(second.request("GET", "/who").send().await.text(), "second");
    assert_eq!(
        first.request("GET", "/only-second").send().await.status,
        404
    );
    assert_eq!(
        second.request("GET", "/only-second").send().await.status,
        200
    );

    // Its own clock.
    first.clock().advance(Duration::from_secs(90));
    let now = |response: oxleaf::testing::TestResponse| {
        response.header("oxleaf-test-now").map(str::to_owned)
    };
    assert_eq!(
        now(first.request("GET", "/who").send().await).as_deref(),
        Some("2026-12-01T12:01:30Z")
    );
    assert_eq!(
        now(second.request("GET", "/who").send().await).as_deref(),
        Some("2027-01-05T08:30:00.123Z")
    );

    // And its own database.
    assert_ne!(database_name(&first).await, database_name(&second).await);
    first
        .database()
        .query(
            "CREATE TABLE kit_notes (id INTEGER PRIMARY KEY, title TEXT NOT NULL)",
            &[],
        )
        .await;
    first
        .database()
        .query(
            "INSERT INTO kit_notes (id, title) VALUES ($1, $2)",
            &[json!(1), json!("One")],
        )
        .await;
    second
        .database()
        .query(
            "CREATE TABLE kit_notes (id INTEGER PRIMARY KEY, title TEXT NOT NULL)",
            &[],
        )
        .await;
    assert_eq!(first.database().count("kit_notes").await, 1);
    assert_eq!(second.database().count("kit_notes").await, 0);
}

#[laravel::test]
async fn a_request_goes_through_the_http_layer_to_a_route() {
    let app = kit_app()
        .route("GET", "/ping", 200, "pong")
        .route("POST", "/things", 201, r#"{"created":true}"#)
        .route("DELETE", "/things/7", 204, "")
        .build()
        .await;

    let pong = app.request("GET", "/ping").send().await;
    assert_eq!(pong.status, 200);
    assert_eq!(pong.body, b"pong");
    assert_eq!(pong.text(), "pong");
    // The route's handler reads the app clock inside the request.
    assert_eq!(pong.header("Oxleaf-Test-Now"), Some(FIXTURE_NOW));

    let created = app
        .request("POST", "/things")
        .header("accept", "application/json")
        .json(json!({ "title": "One" }))
        .send()
        .await;
    assert_eq!(created.status, 201);
    assert_eq!(created.json(), json!({ "created": true }));

    let deleted = app
        .request("DELETE", "/things/7")
        .body("application/octet-stream", vec![0, 159, 146, 150])
        .send()
        .await;
    assert_eq!(deleted.status, 204);
    assert!(deleted.body.is_empty());

    // The method and the path both count; nothing else answers.
    assert_eq!(app.request("POST", "/ping").send().await.status, 405);
    assert_eq!(app.request("GET", "/missing").send().await.status, 404);
    // The framework's health route, which every app of the kit registers as the fixture apps do.
    let health = app.request("GET", "/up").send().await;
    assert_eq!(health.status, 200, "{}", health.text());
    assert_eq!(health.header("oxleaf-test-url"), None);
}

#[laravel::test]
async fn a_request_carries_the_host_of_the_admin_origin_unless_the_test_names_another() {
    let app = kit_app()
        .env("APP_URL", "http://shop.localhost:8000")
        .env("OXLEAF_ADMIN_URL", "http://admin.localhost:8000")
        .route("GET", "/ping", 200, "pong")
        .build()
        .await;

    let default = app.request("GET", "/ping?page=2").send().await;
    // The host of APP_URL is a known host too.
    let named = app
        .request("GET", "/ping?page=2")
        .host("shop.localhost:8000")
        .send()
        .await;
    // The site of the kit's registration has the kit's default origin.
    let site = app.request("GET", "/ping").site("kit-en").send().await;
    // A path without its leading slash is the same path.
    let bare = app.request("GET", "ping").send().await;

    // The route's handler answers the URL of the request as the app saw it.
    assert_eq!(
        default.header("oxleaf-test-url"),
        Some("http://admin.localhost:8000/ping?page=2")
    );
    assert_eq!(
        named.header("oxleaf-test-url"),
        Some("http://shop.localhost:8000/ping?page=2")
    );
    assert_eq!(
        site.header("oxleaf-test-url"),
        Some("http://localhost:8000/ping")
    );
    assert_eq!(
        bare.header("oxleaf-test-url"),
        Some("http://admin.localhost:8000/ping")
    );

    // A host the app does not know gets the unknown-host answer instead of the route.
    let unknown = app
        .request("GET", "/ping")
        .host("brand-b.localhost:8000")
        .send()
        .await;
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    assert_eq!(unknown.header("oxleaf-test-url"), None);
}

#[laravel::test]
async fn a_console_command_runs_in_the_test_process() {
    let app = kit_app().build().await;

    // A framework command that reads this app's database: every migration ran.
    let status = app.command(&["migrate:status"]).await;
    assert_eq!(status.exit_code, 0, "{status:?}");
    assert_eq!(status.stderr, "", "{status:?}");
    let ran: Vec<&str> = status
        .stdout
        .lines()
        .skip(1)
        .filter(|line| line.ends_with(" ran"))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    // The embedded migrations, in order: the ten of the storage and user tables by name, then the
    // audit log's and the agent tokens'. The audit log's name holds a table name that only the
    // audit module and the migrations may name (AC-AUDLOG-17), so both are compared with the
    // files in `database/migrations`.
    assert_eq!(
        ran.len(),
        usize::try_from(OXLEAF_MIGRATIONS).expect("a count"),
        "{status:?}"
    );
    assert_eq!(
        ran[..10],
        [
            "2026_12_02_100001_oxleaf_trees",
            "2026_12_02_100002_oxleaf_localizations",
            "2026_12_02_100003_oxleaf_documents",
            "2026_12_02_100004_oxleaf_indexes",
            "2026_12_02_100005_oxleaf_relations",
            "2026_12_02_100006_oxleaf_search",
            "2026_12_02_300001_oxleaf_users",
            "2026_12_02_300002_oxleaf_sessions",
            "2026_12_02_300003_oxleaf_invitations",
            "2026_12_02_300004_oxleaf_ui_state",
        ],
        "{status:?}"
    );
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("database/migrations");
    let mut files: Vec<String> = std::fs::read_dir(&directory)
        .expect("the migrations directory")
        .filter_map(|entry| {
            let name = entry.expect("an entry").file_name();
            name.to_str()?.strip_suffix(".rs").map(str::to_owned)
        })
        .collect();
    files.sort();
    assert_eq!(ran, files, "{status:?}");
    assert!(ran[10].starts_with("2026_12_02_300005_"), "{status:?}");
    assert!(ran[11].starts_with("2026_12_02_300006_"), "{status:?}");

    let list = app.command(&["list"]).await;
    assert_eq!(list.exit_code, 0, "{list:?}");
    assert!(list.stdout.contains("migrate:status"), "{list:?}");
    assert_eq!(list.stderr, "", "{list:?}");

    let unknown = app.command(&["kit:no-such-command"]).await;
    assert_ne!(unknown.exit_code, 0, "{unknown:?}");
    assert!(
        unknown.stderr.contains("kit:no-such-command"),
        "{unknown:?}"
    );
}

#[laravel::test]
async fn a_console_command_reads_the_given_stdin_and_writes_to_the_apps_log_and_mailbox() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = json!({
        "name": "Piped Person",
        "email": "piped@oxleaf.test",
        "assignments": [{ "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }],
    })
    .to_string();

    let output = app
        .command_with_stdin(
            &[
                "oxleaf:user:invite",
                "--as",
                "ada@oxleaf.test",
                "--input",
                "-",
            ],
            &input,
        )
        .await;

    // The input came from the given text, and what lives in memory per app (the write log, the
    // mailbox) is this app's: the in-process run of the AC-INSTALL-20 and AC-INSTALL-25 checks
    // relies on it.
    assert_eq!(output.exit_code, 0, "{output:?}");
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "InviteUser");
    assert_eq!(log[0].source, Source::Cli);
    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "piped@oxleaf.test");
}

#[laravel::test]
async fn the_database_is_read_as_json_rows() {
    let app = kit_app().build().await;
    let database = app.database();
    let (id, time, document) = match app.db() {
        Db::Sqlite => ("TEXT", "TEXT", "TEXT"),
        Db::Postgres => ("uuid", "timestamptz", "jsonb"),
    };
    database
        .query(
            &format!(
                "CREATE TABLE kit_things (id {id} PRIMARY KEY, title TEXT NOT NULL, position INTEGER NOT NULL, \
                 weight DOUBLE PRECISION, done BOOLEAN NOT NULL, created_at {time} NOT NULL, document {document}, note TEXT)"
            ),
            &[],
        )
        .await;

    let insert = "INSERT INTO kit_things (id, title, position, weight, done, created_at, document, note) \
                  VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";
    let inserted = database
        .query(
            insert,
            &[
                json!("0b9f4a6e-1c2d-4e3f-8a9b-0c1d2e3f4a5b"),
                json!("One"),
                json!(1),
                json!(2.5),
                json!(true),
                json!("2026-12-01T12:00:00.000Z"),
                json!({ "title": "One", "tags": ["a", "b"] }),
                Value::Null,
            ],
        )
        .await;
    assert!(inserted.is_empty());
    database
        .query(
            insert,
            &[
                json!("7c1e2d3f-4a5b-4c6d-9e8f-0a1b2c3d4e5f"),
                json!("Two"),
                json!(2),
                Value::Null,
                json!(false),
                json!("2026-12-01T12:00:01.500Z"),
                Value::Null,
                json!("second"),
            ],
        )
        .await;

    assert_eq!(database.count("kit_things").await, 2);

    let rows = database
        .query(
            "SELECT id, title, position, weight, done, created_at, note FROM kit_things WHERE position >= $1 ORDER BY position",
            &[json!(1)],
        )
        .await;
    assert_eq!(
        rows.iter().cloned().map(Value::Object).collect::<Vec<_>>(),
        [
            json!({
                "id": "0b9f4a6e-1c2d-4e3f-8a9b-0c1d2e3f4a5b", "title": "One", "position": 1, "weight": 2.5,
                "done": true, "created_at": "2026-12-01T12:00:00.000Z", "note": null
            }),
            json!({
                "id": "7c1e2d3f-4a5b-4c6d-9e8f-0a1b2c3d4e5f", "title": "Two", "position": 2, "weight": null,
                "done": false, "created_at": "2026-12-01T12:00:01.500Z", "note": "second"
            }),
        ]
    );
    // The columns come in the order of the statement.
    assert_eq!(
        rows[0].keys().collect::<Vec<_>>(),
        [
            "id",
            "title",
            "position",
            "weight",
            "done",
            "created_at",
            "note"
        ]
    );

    // A parameter in the form of a UUID or a time finds its row on both databases.
    let found = database
        .query(
            "SELECT title FROM kit_things WHERE id = $1 AND created_at = $2",
            &[
                json!("7c1e2d3f-4a5b-4c6d-9e8f-0a1b2c3d4e5f"),
                json!("2026-12-01T12:00:01.500Z"),
            ],
        )
        .await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["title"], json!("Two"));

    // A JSON column: a value on Postgres, the stored text on SQLite.
    let documents = database
        .query("SELECT document FROM kit_things ORDER BY position", &[])
        .await;
    let stored = json!({ "title": "One", "tags": ["a", "b"] });
    match app.db() {
        Db::Sqlite => assert_eq!(
            serde_json::from_str::<Value>(documents[0]["document"].as_str().expect("text"))
                .expect("JSON"),
            stored
        ),
        Db::Postgres => assert_eq!(documents[0]["document"], stored),
    }
    assert_eq!(documents[1]["document"], Value::Null);
}

#[laravel::test]
#[should_panic(expected = "TestDatabase::query failed")]
async fn a_statement_that_fails_panics() {
    let app = kit_app().build().await;

    app.database()
        .query("SELECT * FROM kit_no_such_table", &[])
        .await;
}

#[laravel::test]
#[should_panic(expected = "TestDatabase::count takes a table name")]
async fn count_takes_only_a_table_name() {
    let app = kit_app().build().await;

    app.database()
        .count("migrations; DROP TABLE migrations")
        .await;
}

#[laravel::test]
async fn the_database_is_gone_after_the_last_handle_drops() {
    let witness = kit_app().build().await;
    let app = kit_app().build().await;
    let db = app.db();
    let name = database_name(&app).await;
    assert!(database_exists(&witness, db, &name).await);

    // A clone and a database handle keep the app alive.
    let clone = app.clone();
    let database = app.database();
    drop(app);
    assert!(database_exists(&witness, db, &name).await);
    assert_eq!(database.count("migrations").await, OXLEAF_MIGRATIONS);
    drop(database);
    assert!(database_exists(&witness, db, &name).await);
    assert_eq!(clone.request("GET", "/missing").send().await.status, 404);

    drop(clone);
    assert!(
        !database_exists(&witness, db, &name).await,
        "{name} is still there"
    );
    // The other app is untouched.
    assert_eq!(
        witness.database().count("migrations").await,
        OXLEAF_MIGRATIONS
    );
}

#[laravel::test]
async fn the_builder_can_name_the_database_whatever_the_process_says() {
    let app = kit_app().db(Db::Sqlite).build().await;

    assert_eq!(app.db(), Db::Sqlite);
    let rows = app
        .database()
        .query("SELECT sqlite_version() AS version", &[])
        .await;
    let version = rows[0]["version"].as_str().expect("a version");
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().expect("a number"));
    let (major, minor) = (parts.next().expect("major"), parts.next().expect("minor"));
    // The lowest SQLite that Oxleaf supports is 3.35.
    assert!((major, minor) >= (3, 35), "{version}");
}

#[laravel::test]
async fn the_registration_function_runs_once_per_app() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let app = TestApp::builder()
        .configure(move |oxleaf| {
            counted.fetch_add(1, Ordering::SeqCst);
            one_site_group(oxleaf);
        })
        .route("GET", "/ping", 200, "pong")
        .build()
        .await;

    assert_eq!(app.request("GET", "/ping").send().await.status, 200);
    assert_eq!(app.command(&["list"]).await.exit_code, 0);

    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn an_app_that_does_not_boot_is_a_boot_failure() {
    let failure = kit_app()
        .env("OXLEAF_TEST_NOW", "yesterday")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.message.contains(
            "`OXLEAF_TEST_NOW` is set to `yesterday`, which is invalid: it isn't an RFC 3339 UTC time"
        ),
        "{}",
        failure.message
    );

    // A value the framework refuses for one of its own sections is a boot failure as well.
    let failure = kit_app()
        .env("APP_DEBUG", "maybe")
        .try_build()
        .await
        .err()
        .expect("the app is not created");
    assert!(failure.message.contains("APP_DEBUG"), "{}", failure.message);
}

#[laravel::test]
#[should_panic(expected = "`OXLEAF_TEST_NOW` is set to `yesterday`, which is invalid")]
async fn build_panics_with_the_boot_error() {
    let _app = kit_app().env("OXLEAF_TEST_NOW", "yesterday").build().await;
}

#[laravel::test]
async fn an_app_outside_test_mode_has_no_test_clock() {
    let app = kit_app()
        .env("OXLEAF_TEST_MODE", "0")
        .route("GET", "/now", 200, "")
        .build()
        .await;

    // The system clock answers, not the fixtures' now.
    let response = app.request("GET", "/now").send().await;
    let now = response.header("oxleaf-test-now").expect("the header");
    assert!(now > "2026-12-02", "{now}");

    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = app.clock();
    }))
    .expect_err("clock() panics");
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .expect("a message");
    assert!(message.contains("the app has no test clock"), "{message}");
}

#[laravel::test]
async fn a_postgres_app_without_the_cluster_url_panics_with_the_command_to_run() {
    if is_child("build") {
        eprintln!("child: calling build");
        let _app = TestApp::builder().db(Db::Postgres).build().await;
        eprintln!("child: build returned");
        return;
    }

    let child = rerun(
        "harn::a_postgres_app_without_the_cluster_url_panics_with_the_command_to_run",
        "build",
        &[("OXLEAF_TEST_PG_URL", None)],
    );
    let stderr = text(&child.stderr);

    assert!(!child.status.success(), "the child passed:\n{stderr}");
    assert!(stderr.contains("child: calling build"), "{stderr}");
    assert!(
        stderr.contains("OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start"),
        "{stderr}"
    );
    assert!(!stderr.contains("child: build returned"), "{stderr}");
}

/// The body after the macro runs only on the named database.
fn runs_on(db: Db) -> bool {
    fn guarded(db: Db, ran: &mut bool) {
        oxleaf::testing::skip_unless_db!(db);
        *ran = true;
    }
    let mut ran = false;
    guarded(db, &mut ran);
    ran
}

/// The body after the macro runs only when the experiment recorded the value.
fn runs_for_outcome(two: Option<(&str, &str)>, three: Option<(&str, &str, &str)>) -> bool {
    fn guarded_two(experiment: &str, value: &str, ran: &mut bool) {
        oxleaf::testing::skip_unless_outcome!(experiment, value);
        *ran = true;
    }
    fn guarded_three(experiment: &str, key: &str, value: &str, ran: &mut bool) {
        oxleaf::testing::skip_unless_outcome!(experiment, key, value);
        *ran = true;
    }
    let mut ran = false;
    if let Some((experiment, value)) = two {
        guarded_two(experiment, value, &mut ran);
    }
    if let Some((experiment, key, value)) = three {
        guarded_three(experiment, key, value, &mut ran);
    }
    ran
}

#[test]
fn skip_unless_db_returns_from_the_test_in_the_other_run() {
    if is_child("skip") {
        // In a process on SQLite, a Postgres test returns after printing its line.
        let ran = runs_on(Db::Postgres);
        eprintln!("child: ran={ran}");
        return;
    }

    assert_eq!(runs_on(Db::Sqlite), current_db() == Db::Sqlite);
    assert_eq!(runs_on(Db::Postgres), current_db() == Db::Postgres);

    let child = rerun(
        "harn::skip_unless_db_returns_from_the_test_in_the_other_run",
        "skip",
        &[("OXLEAF_TEST_DB", Some("sqlite"))],
    );
    let stderr = text(&child.stderr);
    assert!(child.status.success(), "{stderr}");
    assert!(
        stderr.lines().any(|line| line == "oxleaf-skip: db"),
        "{stderr}"
    );
    assert!(stderr.contains("child: ran=false"), "{stderr}");
}

#[test]
fn skip_unless_outcome_returns_from_the_test_unless_the_outcome_is_recorded() {
    // What the repository records decides; the reader is the one of AC-HARN-64.
    let dual = oxleaf::testing::outcome("inertia-dual", None);
    let avif = oxleaf::testing::outcome("image-formats", Some("avif"));

    if is_child("skip") {
        let ran = runs_for_outcome(Some(("inertia-dual", "no-such-outcome")), None)
            || runs_for_outcome(None, Some(("image-formats", "avif", "no-such-value")));
        eprintln!("child: ran={ran}");
        return;
    }

    for value in ["inertia-react", "spa"] {
        assert_eq!(
            runs_for_outcome(Some(("inertia-dual", value)), None),
            dual.as_deref() == Some(value),
            "{value}"
        );
    }
    for value in ["on", "off"] {
        assert_eq!(
            runs_for_outcome(None, Some(("image-formats", "avif", value))),
            avif.as_deref() == Some(value),
            "{value}"
        );
    }

    let child = rerun(
        "harn::skip_unless_outcome_returns_from_the_test_unless_the_outcome_is_recorded",
        "skip",
        &[],
    );
    let stderr = text(&child.stderr);
    assert!(child.status.success(), "{stderr}");
    assert_eq!(
        stderr
            .lines()
            .filter(|line| *line == "oxleaf-skip: outcome")
            .count(),
        2,
        "{stderr}"
    );
    assert!(stderr.contains("child: ran=false"), "{stderr}");
}

// --- The mailbox (S-08: harness.md 4.3, editorial-access.md 11.8) --------------------------------

/// The `InviteUser` of AC-HARN-38: `new@oxleaf.test` with one assignment, Editor on `demo`.
fn invite_new() -> oxleaf::auth::InviteUser {
    oxleaf::auth::InviteUser {
        name: "New Person".to_owned(),
        email: "new@oxleaf.test".to_owned(),
        admin_language: oxleaf::auth::AdminLanguage::En,
        assignments: vec![oxleaf::auth::AssignmentInput {
            role: "editor".to_owned(),
            scope: oxleaf::auth::Scope::SiteGroup("demo".to_owned()),
            panels: oxleaf::auth::PanelLimit::All,
        }],
    }
}

#[laravel::test]
async fn ac_harn_38_the_mailbox_captures_the_mail_of_an_invitation() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.as_user("ada")
        .dispatch(invite_new())
        .await
        .expect("ada invites");

    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "new@oxleaf.test");
    assert_eq!(mails[0].links.len(), 1, "{:?}", mails[0]);
    assert!(
        mails[0].links[0].starts_with("http://localhost:8000/admin/invitation/"),
        "{:?}",
        mails[0]
    );
    assert!(
        mails[0].text.contains(&mails[0].links[0]),
        "the link is in the text: {:?}",
        mails[0]
    );
}

#[laravel::test]
async fn ac_harn_39_fail_next_mail_fails_one_hand_off() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.fail_next_mail();

    let first = app.as_user("ada").dispatch(invite_new()).await;
    let second = app.as_user("ada").dispatch(invite_new()).await;

    let error = first.expect_err("the first hand-off fails");
    assert_eq!(error.kind, oxleaf::ErrorKind::Unavailable, "{error}");
    second.expect("the second hand-off succeeds");
    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "new@oxleaf.test");
}

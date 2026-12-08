//! INSTALL: the service provider and its boot checks.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-INSTALL-05 runs on an
//! empty database of the run's database, which it creates and removes. AC-INSTALL-06 is a static
//! check (`tests/harness/checks/starter.checks.ts`). The checks of `oxleaf:user` run the `starter`
//! binary, which the gate `build` builds.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::Application;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use oxleaf::OxleafServiceProvider;
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::auth::{Role, SignIn};
use oxleaf::site::SiteRegistry;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::harness_mini;

#[laravel::test]
async fn ac_install_03_configure_runs_once_however_many_requests_and_commands_follow() {
    // Through the provider itself, as a site's `src/app.rs` adds it: the provider runs
    // `configure`.
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_URL", "http://localhost:8000"),
            ("OXLEAF_SITE_LAB_EN_URL", "http://localhost:8000"),
            ("OXLEAF_SITE_LAB_NL_URL", "http://localhost:8000"),
        ])
        .with_providers(move |providers| {
            let counted = Arc::clone(&counted);
            providers.add(OxleafServiceProvider::new(move |ox| {
                counted.fetch_add(1, Ordering::SeqCst);
                harness_mini::configure(ox);
            }));
        })
        .create();
    app.boot().await.expect("the app boots");
    for path in ["/", "/nl/", "/admin"] {
        let _ = app.get(path).await;
    }
    let listed = app.command_args(["list"]).await;

    assert_eq!(listed.exit_code(), 0, "{}", listed.error_output());
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Through the test kit, which builds every app through the same provider.
    let kit_calls = Arc::new(AtomicUsize::new(0));
    let kit_counted = Arc::clone(&kit_calls);
    let app = TestApp::builder()
        .configure(move |ox| {
            kit_counted.fetch_add(1, Ordering::SeqCst);
            harness_mini::configure(ox);
        })
        .user(harness_mini::uma())
        .build()
        .await;
    for path in ["/", "/nl/", "/admin"] {
        let _ = app.request("GET", path).send().await;
    }
    let listed = app.command(&["list"]).await;

    assert_eq!(listed.exit_code, 0, "{}", listed.stderr);
    assert_eq!(kit_calls.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn ac_install_04_check_3_stops_the_boot_before_check_4() {
    /// `HarnessMini` with a second role `all`, which check 4 refuses.
    fn twice_all(ox: &mut oxleaf::Oxleaf) {
        harness_mini::configure(ox);
        ox.role(Role::new("all"));
    }
    // With the site variable, check 4 stops the same registration.
    let roles_only = harness_mini::builder()
        .configure(twice_all)
        .try_build()
        .await
        .err()
        .expect("the app does not boot");
    assert!(
        roles_only.message.contains("duplicate role"),
        "{}",
        roles_only.message
    );

    let failure = harness_mini::builder()
        .configure(twice_all)
        // An empty value leaves the variable unset.
        .env("OXLEAF_SITE_LAB_EN_URL", "")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(!failure.site_errors.is_empty(), "{}", failure.message);
    assert!(
        failure.site_errors.iter().any(
            |error| error.code == "site.url_missing" && error.site.as_deref() == Some("lab-en")
        ),
        "{:#?}",
        failure.site_errors
    );
    assert!(
        !failure.message.contains("duplicate role"),
        "{}",
        failure.message
    );
}

/// An empty database of the database the run tests on: a new SQLite file under
/// `target/harness/db`, or a new Postgres database of the harness cluster. Dropping it removes it.
struct EmptyDatabase {
    connection: &'static str,
    url: String,
    place: EmptyPlace,
}

enum EmptyPlace {
    Sqlite(std::path::PathBuf),
    Postgres { maintenance: String, name: String },
}

impl EmptyDatabase {
    async fn create() -> EmptyDatabase {
        let id = uuid::Uuid::new_v4().simple().to_string();
        match oxleaf::testing::current_db() {
            oxleaf::testing::Db::Sqlite => {
                let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target/harness/db");
                std::fs::create_dir_all(&directory).expect("the database directory");
                let path = directory.join(format!("t_empty_{id}.sqlite"));
                EmptyDatabase {
                    connection: "sqlite",
                    url: format!("sqlite://{}?mode=rwc", path.display()),
                    place: EmptyPlace::Sqlite(path),
                }
            }
            oxleaf::testing::Db::Postgres => {
                use laravel::db::sqlx::{self, AssertSqlSafe, Connection as _};
                let maintenance = std::env::var("OXLEAF_TEST_PG_URL")
                    .expect("OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start");
                let name = format!("oxleaf_t_empty_{id}");
                let mut connection = sqlx::postgres::PgConnection::connect(&maintenance)
                    .await
                    .expect("the harness cluster");
                sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
                    .execute(&mut connection)
                    .await
                    .expect("an empty database");
                let _ = connection.close().await;
                let (server, _) = maintenance
                    .split_once('?')
                    .map_or((maintenance.as_str(), ""), |(server, query)| {
                        (server, query)
                    });
                let base = server.rsplit_once('/').map_or(server, |(base, _)| base);
                EmptyDatabase {
                    connection: "postgres",
                    url: format!("{base}/{name}"),
                    place: EmptyPlace::Postgres { maintenance, name },
                }
            }
        }
    }

    async fn remove(self) {
        match self.place {
            EmptyPlace::Sqlite(path) => {
                for suffix in ["", "-wal", "-shm", "-journal"] {
                    let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
                }
            }
            EmptyPlace::Postgres { maintenance, name } => {
                use laravel::db::sqlx::{self, AssertSqlSafe, Connection as _};
                if let Ok(mut connection) =
                    sqlx::postgres::PgConnection::connect(&maintenance).await
                {
                    let _ = sqlx::raw_sql(AssertSqlSafe(format!(
                        "DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"
                    )))
                    .execute(&mut connection)
                    .await;
                    let _ = connection.close().await;
                }
            }
        }
    }
}

#[laravel::test]
async fn ac_install_05_the_app_boots_on_an_empty_database_and_migrate_creates_the_tables() {
    let database = EmptyDatabase::create().await;
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_URL", "http://localhost:8000"),
            ("OXLEAF_SITE_LAB_EN_URL", "http://localhost:8000"),
            ("OXLEAF_SITE_LAB_NL_URL", "http://localhost:8000"),
            ("DB_CONNECTION", database.connection),
            ("DATABASE_URL", database.url.as_str()),
        ])
        .with_providers(|providers| {
            providers.add(OxleafServiceProvider::new(harness_mini::configure));
        })
        .create();

    let booted = app.boot().await;
    let migrated = app.command_args(["migrate", "--force"]).await;
    let mut counts = Vec::new();
    for table in [
        "oxleaf_leaves",
        "oxleaf_users",
        "oxleaf_assets",
        "oxleaf_redirects",
    ] {
        let count = app
            .scope(async || laravel::db::table(table).count().await)
            .await
            .map_err(|error| format!("{error:#}"));
        counts.push((table, count));
    }
    // Only the audit module names the audit log's table: an empty page of the log reads it.
    let audit = app.resolve::<AuditLog>().await;
    let audit_total = app
        .scope(async || {
            audit
                .list(AuditList::default())
                .await
                .map(|page| page.total)
        })
        .await
        .map_err(|error| error.to_string());
    counts.push(("the audit log", audit_total));
    app.resolve::<laravel::db::DatabaseManager>()
        .await
        .shutdown()
        .await;
    database.remove().await;

    assert!(booted.is_ok(), "{booted:?}");
    assert_eq!(
        migrated.exit_code(),
        0,
        "{}\n{}",
        migrated.output(),
        migrated.error_output()
    );
    for (table, count) in counts {
        assert_eq!(count, Ok(0), "{table}");
    }
}

/// A valid password of 12 to 128 characters.
const VALID_PASSWORD: &str = "correct horse battery 42";

/// The users `ada` lists whose name or email contains `q`.
async fn users_matching(app: &TestApp, q: &str) -> Vec<Value> {
    app.as_user("ada")
        .read_json("user_list", json!({ "q": q }))
        .await
        .expect("ada lists the users")["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The user `ada` reads with `user_get`, found by email.
async fn user_with_email(app: &TestApp, email: &str) -> Value {
    let found: Vec<Value> = users_matching(app, email)
        .await
        .into_iter()
        .filter(|user| user["email"] == email)
        .collect();
    assert_eq!(found.len(), 1, "one user {email}: {found:?}");
    app.as_user("ada")
        .read_json("user_get", json!({ "user": found[0]["id"] }))
        .await
        .expect("ada reads the user")
}

/// The number of users `ada` lists.
async fn user_total(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("user_list", json!({}))
        .await
        .expect("ada lists the users")["total"]
        .as_u64()
        .expect("a total")
}

/// The keys of the problems of a `validation_failed` error on standard error.
#[track_caller]
fn problem_keys(stderr: &str) -> Vec<String> {
    let error: Value = serde_json::from_str(stderr.trim_end()).unwrap_or_else(|error| {
        panic!("standard error is not one JSON object ({error}): {stderr:?}")
    });
    assert_eq!(error["error"]["kind"], "validation_failed", "{stderr}");
    error["error"]["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|problem| problem["key"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[laravel::test]
async fn ac_install_20_oxleaf_user_creates_an_administrator_on_every_site_group() {
    const ARGS: [&str; 6] = [
        "oxleaf:user",
        "--email",
        "root@oxleaf.test",
        "--name",
        "Root Admin",
        "--password-stdin",
    ];
    const STDIN: &str = "correct-horse-42\n";
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app.bin("starter").args(&ARGS).stdin(STDIN).run().await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(
        output.stdout,
        "Created user root@oxleaf.test: administrator on demo, brand-b.\n"
    );
    let root = user_with_email(&app, "root@oxleaf.test").await;
    assert_eq!(root["status"], "active");
    assert_eq!(root["admin_language"], "en");
    let assignments: Vec<Value> = root["assignments"]
        .as_array()
        .expect("assignments")
        .iter()
        .map(|a| json!([a["role"], a["scope"], a["panels"]]))
        .collect();
    assert_eq!(assignments.len(), 2, "{assignments:?}");
    for group in ["demo", "brand-b"] {
        assert!(
            assignments.contains(&json!(["administrator", { "site_group": group }, "all"])),
            "{group}: {assignments:?}"
        );
    }
    let session = app
        .scope(async || {
            oxleaf::auth::sign_in(SignIn {
                email: "root@oxleaf.test".to_owned(),
                password: "correct-horse-42".into(),
            })
            .await
        })
        .await
        .expect("root signs in");
    assert_eq!(json!(session.user), root["id"]);
    let audit = app
        .resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page");
    assert_eq!(audit.total, 10);

    // The write log lives in memory, per app: the binary's ends with its process. The same command
    // with the same standard input, run in the test's process on an app with the same fixture,
    // writes to that app's log.
    let here = TestApp::fixture(Fixture::Ux).await;
    let in_process = here.command_with_stdin(&ARGS, STDIN).await;
    assert_eq!(in_process.exit_code, 0, "{in_process:?}");
    assert_eq!(in_process.stdout, output.stdout, "{in_process:?}");
    assert_eq!(
        user_with_email(&here, "root@oxleaf.test").await["status"],
        "active"
    );
    assert!(here.write_log().is_empty(), "{:?}", here.write_log());
}

#[laravel::test]
async fn ac_install_21_a_taken_email_exits_7_with_users_email_taken() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user",
            "--email",
            "PAULA@oxleaf.test",
            "--name",
            "Second Paula",
            "--password-stdin",
        ])
        .stdin(&format!("{VALID_PASSWORD}\n"))
        .run()
        .await;

    assert_eq!(output.exit_code, 7, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        problem_keys(&output.stderr).contains(&"users.emailTaken".to_owned()),
        "{output:?}"
    );
    assert_eq!(user_total(&app).await, 8);
}

#[laravel::test]
async fn ac_install_22_a_password_outside_12_to_128_characters_exits_7() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let long = "a".repeat(129);

    for (password, key) in [
        ("short", "auth.passwordTooShort"),
        (long.as_str(), "auth.passwordTooLong"),
    ] {
        let output = app
            .bin("starter")
            .args(&[
                "oxleaf:user",
                "--email",
                "short@oxleaf.test",
                "--name",
                "Short",
                "--password-stdin",
            ])
            .stdin(&format!("{password}\n"))
            .run()
            .await;
        assert_eq!(output.exit_code, 7, "{key}: {output:?}");
        assert!(
            problem_keys(&output.stderr).contains(&key.to_owned()),
            "{key}: {output:?}"
        );
    }

    assert!(users_matching(&app, "short@oxleaf.test").await.is_empty());
    assert_eq!(user_total(&app).await, 8);
}

#[laravel::test]
async fn ac_install_23_role_scope_and_language_options_shape_the_one_assignment() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user",
            "--email",
            "vera@oxleaf.test",
            "--name",
            "Vera",
            "--role",
            "editor",
            "--scope",
            "demo-nl",
            "--language",
            "nl",
            "--password-stdin",
        ])
        .stdin(&format!("{VALID_PASSWORD}\n"))
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let vera = user_with_email(&app, "vera@oxleaf.test").await;
    assert_eq!(vera["admin_language"], "nl");
    let assignments = vera["assignments"].as_array().expect("assignments");
    assert_eq!(assignments.len(), 1, "{assignments:?}");
    assert_eq!(assignments[0]["role"], "editor");
    // A site scope: the site `demo-nl` of the site group `demo`.
    assert_eq!(assignments[0]["scope"], json!({ "site": "demo-nl" }));
    assert_eq!(
        app.resolve::<SiteRegistry>()
            .group_of("demo-nl")
            .map(|group| group.handle().to_owned())
            .as_deref(),
        Some("demo")
    );
}

#[laravel::test]
async fn ac_install_24_an_unknown_role_scope_or_language_or_two_password_sources_exit_2() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = [
        "oxleaf:user",
        "--email",
        "x@oxleaf.test",
        "--name",
        "X",
        "--password-stdin",
    ];

    for extra in [
        &["--role", "wizard"][..],
        &["--scope", "mars"],
        &["--language", "de"],
        &["--invite"],
    ] {
        let output = app
            .bin("starter")
            .args(&base)
            .args(extra)
            .stdin(&format!("{VALID_PASSWORD}\n"))
            .run()
            .await;
        assert_eq!(output.exit_code, 2, "{extra:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{extra:?}: {output:?}");
    }

    assert_eq!(user_total(&app).await, 8);
}

#[laravel::test]
async fn ac_install_25_invite_creates_an_invited_user_and_prints_a_working_link() {
    const ARGS: [&str; 7] = [
        "oxleaf:user",
        "--email",
        "inv@oxleaf.test",
        "--name",
        "Invited",
        "--invite",
        "--json",
    ];
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app.bin("starter").args(&ARGS).run().await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let created: Value = serde_json::from_str(output.stdout.trim_end()).expect("one JSON object");
    assert_eq!(created["status"], "invited");
    let url = created["invitation_url"]
        .as_str()
        .expect("an invitation URL");
    let prefix = format!("{}/admin/invitation/", app.config().admin_origin());
    assert!(url.starts_with(&prefix), "{url}");
    let invited = user_with_email(&app, "inv@oxleaf.test").await;
    assert_eq!(invited["status"], "invited");
    assert_eq!(invited["invitation"]["expires_at"], "2026-12-08T12:00:00Z");

    // The mailbox lives in memory, per app: a mail the binary handed to its mailer would stay in
    // its own process. The same command, run in the test's process on an app with the same fixture
    // and, as the binary has, an empty pipe for standard input, hands every mail to that app's
    // mailbox.
    let here = TestApp::fixture(Fixture::Ux).await;
    let in_process = here.command_with_stdin(&ARGS, "").await;
    assert_eq!(in_process.exit_code, 0, "{in_process:?}");
    let created_here: Value =
        serde_json::from_str(in_process.stdout.trim_end()).expect("one JSON object");
    assert_eq!(created_here["status"], "invited");
    assert_eq!(
        user_with_email(&here, "inv@oxleaf.test").await["status"],
        "invited"
    );
    assert!(here.mailbox().is_empty(), "{:?}", here.mailbox());

    // The token is the link's fragment.
    let token = url
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_prefix('#'))
        .expect("the token")
        .to_owned();
    app.scope(async move || oxleaf::auth::invitation_accept(&token, VALID_PASSWORD.into()).await)
        .await
        .expect("the invitation is accepted");
    assert_eq!(
        user_with_email(&app, "inv@oxleaf.test").await["status"],
        "active"
    );
}

#[laravel::test]
async fn ac_install_26_without_a_password_source_and_no_terminal_it_exits_2() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user",
            "--email",
            "pipe@oxleaf.test",
            "--name",
            "Pipe",
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 2, "{output:?}");
    assert_eq!(output.stderr, "Pass --password-stdin or --invite.\n");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(users_matching(&app, "pipe@oxleaf.test").await.is_empty());
    assert_eq!(user_total(&app).await, 8);
}

#[laravel::test]
async fn oxleaf_user_without_an_administrator_role_needs_role_and_json_shows_site_scopes() {
    // HarnessMini has no role `administrator`: the option is required.
    let app = harness_mini::builder().build().await;
    let missing = app
        .command(&[
            "oxleaf:user",
            "--email",
            "lab@lab.test",
            "--name",
            "Lab",
            "--invite",
        ])
        .await;
    assert_eq!(missing.exit_code, 2, "{missing:?}");
    assert!(missing.stderr.contains("pass --role"), "{missing:?}");

    let ux = TestApp::fixture(Fixture::Ux).await;
    let output = ux
        .command(&[
            "oxleaf:user",
            "--email",
            "site@oxleaf.test",
            "--name",
            "Site",
            "--role",
            "viewer",
            "--scope",
            "demo-nl",
            "--scope",
            "brand-b",
            "--invite",
            "--json",
        ])
        .await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    let created: Value = serde_json::from_str(output.stdout.trim_end()).expect("JSON");
    assert_eq!(
        created["assignments"],
        json!([
            { "role": "viewer", "site_group": "demo", "site": "demo-nl" },
            { "role": "viewer", "site_group": "brand-b", "site": null },
        ])
    );
    // Provisioning writes no audit entry and sends no mail.
    assert_eq!(
        ux.resolve::<AuditLog>()
            .list(AuditList::default())
            .await
            .expect("a page")
            .total,
        10
    );
    assert!(ux.mailbox().is_empty());
}

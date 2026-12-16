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
                use laravel::db::AssertSqlSafe;
                let maintenance = std::env::var("OXLEAF_TEST_PG_URL")
                    .expect("OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start");
                let name = format!("oxleaf_t_empty_{id}");
                let connection = oxleaf::testing::database_connection(&maintenance);
                connection
                    .query(AssertSqlSafe(format!("CREATE DATABASE \"{name}\"")))
                    .unprepared()
                    .await
                    .expect("an empty database");
                connection.close().await;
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
                use laravel::db::AssertSqlSafe;
                let connection = oxleaf::testing::database_connection(&maintenance);
                let _ = connection
                    .query(AssertSqlSafe(format!(
                        "DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"
                    )))
                    .unprepared()
                    .await;
                connection.close().await;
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

/// A copy of an install input (`InstallSkeletonVue` or `InstallSkeletonReact`) in a directory of
/// the test's own under `target/harness/tmp`, removed when the value is dropped.
struct Skeleton(std::path::PathBuf);

impl Skeleton {
    fn copy(input: &str) -> Skeleton {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/install")
            .join(input);
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/harness/tmp")
            .join(format!("install_{input}_{}", uuid::Uuid::new_v4().simple()));
        copy_tree(&source, &target);
        Skeleton(target)
    }

    fn vue() -> Skeleton {
        Skeleton::copy("vue")
    }

    fn react() -> Skeleton {
        Skeleton::copy("react")
    }

    fn root(&self) -> &str {
        self.0.to_str().expect("a UTF-8 path")
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn write(&self, path: &str, content: &str) {
        std::fs::write(self.0.join(path), content)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
    }

    /// Every file under the copy with its bytes, by its path relative to the copy.
    fn files(&self) -> std::collections::BTreeMap<String, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        let mut pending = vec![self.0.clone()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory)
                .expect("a directory")
                .flatten()
            {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let relative = path
                        .strip_prefix(&self.0)
                        .expect("below the copy")
                        .to_string_lossy()
                        .replace('\\', "/");
                    files.insert(relative, std::fs::read(&path).expect("a file"));
                }
            }
        }
        files
    }

    /// Runs `starter oxleaf:install --root <copy>` with further arguments.
    async fn install(&self, app: &TestApp, more: &[&str]) -> oxleaf::testing::CommandOutput {
        let mut args = vec!["oxleaf:install", "--root", self.root()];
        args.extend_from_slice(more);
        app.bin("starter").args(&args).run().await
    }
}

impl Drop for Skeleton {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(source: &std::path::Path, target: &std::path::Path) {
    std::fs::create_dir_all(target).expect("the copy's directory");
    for entry in std::fs::read_dir(source)
        .expect("the input's directory")
        .flatten()
    {
        let path = entry.path();
        let to = target.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &to);
        } else {
            std::fs::copy(&path, &to).expect("a copied file");
        }
    }
}

/// The step lines a run printed: the lines before the first empty one.
fn step_lines(stdout: &str) -> Vec<&str> {
    stdout.lines().take_while(|line| !line.is_empty()).collect()
}

/// The lines of the `.with_auth(|auth, _| { … })` call of an app file.
fn with_auth_lines(app: &str) -> Vec<&str> {
    let lines: Vec<&str> = app.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains(".with_auth(|auth, _| {"))
        .expect("a with_auth call");
    let end = start
        + lines[start..]
            .iter()
            .position(|line| line.trim() == "})")
            .expect("the end of the with_auth call");
    lines[start..=end].to_vec()
}

#[laravel::test]
async fn ac_install_07_install_scaffolds_a_vue_app_and_rewrites_the_provider_line() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    let app_before = skeleton.read("src/app.rs");

    let output = skeleton.install(&app, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(
        step_lines(&output.stdout),
        [
            "created oxleaf.rs src/oxleaf.rs",
            "updated app.provider src/app.rs",
            "updated crate.mod src/main.rs",
            "updated env.example .env.example",
            "updated env .env",
            "unchanged gitignore .gitignore",
            "created page resources/js/pages/Page.vue",
            "created block resources/js/blocks/Text.vue",
            "unchanged migrations -",
        ],
        "{output:?}"
    );
    let app_after = skeleton.read("src/app.rs");
    assert!(app_after.contains("OxleafServiceProvider::new(crate::oxleaf::configure)"));
    assert!(!app_after.contains("installer()"), "{app_after}");
    assert_eq!(with_auth_lines(&app_after), with_auth_lines(&app_before));
    let main = skeleton.read("src/main.rs");
    let lines: Vec<&str> = main.lines().collect();
    let app_module = lines
        .iter()
        .position(|line| *line == "mod app;")
        .expect("mod app;");
    assert_eq!(lines.get(app_module + 1), Some(&"mod oxleaf;"), "{main}");
    assert!(
        skeleton.read(".env.example").ends_with(
            "# Oxleaf: the origin of the site \"main\"\nOXLEAF_SITE_MAIN_URL=http://localhost:8000\n"
        ),
        "{}",
        skeleton.read(".env.example")
    );
}

#[laravel::test]
async fn ac_install_08_a_second_run_changes_no_byte() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    let first = skeleton.install(&app, &[]).await;
    assert_eq!(first.exit_code, 0, "{first:?}");
    let before = skeleton.files();

    let second = skeleton.install(&app, &[]).await;

    assert_eq!(second.exit_code, 0, "{second:?}");
    let steps = step_lines(&second.stdout);
    assert_eq!(steps.len(), 9, "{second:?}");
    assert!(
        steps.iter().all(|line| line.starts_with("unchanged ")),
        "{steps:?}"
    );
    assert!(skeleton.files() == before, "a file changed");
}

#[laravel::test]
async fn ac_install_09_a_dry_run_reports_the_plan_as_json_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    let before = skeleton.files();

    let output = skeleton.install(&app, &["--dry-run", "--json"]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let result: Value = serde_json::from_str(output.stdout.trim_end()).expect("one JSON object");
    let steps = result["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 9, "{result:#}");
    for name in ["oxleaf.rs", "page", "block"] {
        let step = steps
            .iter()
            .find(|step| step["step"] == name)
            .unwrap_or_else(|| panic!("no step {name}"));
        assert_eq!(step["status"], "created", "{result:#}");
    }
    assert!(skeleton.files() == before, "a file was written");
}

#[laravel::test]
async fn ac_install_10_failed_preconditions_exit_10_and_write_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    let manifest: String = skeleton
        .read("Cargo.toml")
        .lines()
        .filter(|line| !line.starts_with("oxleaf"))
        .map(|line| format!("{line}\n"))
        .collect();
    skeleton.write("Cargo.toml", &manifest);
    let app_file: String = skeleton
        .read("src/app.rs")
        .lines()
        .filter(|line| !line.contains("OxleafServiceProvider"))
        .map(|line| format!("{line}\n"))
        .collect();
    skeleton.write("src/app.rs", &app_file);
    let before = skeleton.files();

    let output = skeleton.install(&app, &[]).await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    assert!(
        output
            .stderr
            .contains("Cargo.toml has no dependency on oxleaf"),
        "{output:?}"
    );
    assert!(
        output
            .stderr
            .contains("src/app.rs does not register OxleafServiceProvider"),
        "{output:?}"
    );
    for status in ["created ", "updated ", "unchanged ", "manual "] {
        assert!(
            !output.stdout.lines().any(|line| line.starts_with(status)),
            "{output:?}"
        );
    }
    assert!(skeleton.files() == before, "a file changed");
}

#[laravel::test]
async fn ac_install_11_two_renderer_features_need_the_renderer_option() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    let manifest = skeleton.read("Cargo.toml").replace(
        "oxleaf = { version = \"0.1.0-alpha.5\", features = [\"inertia\"] }",
        "oxleaf = { version = \"0.1.0-alpha.5\", features = [\"inertia\", \"minijinja\"] }",
    );
    assert!(manifest.contains("\"minijinja\""), "{manifest}");
    skeleton.write("Cargo.toml", &manifest);
    let scripts_before: Vec<String> = skeleton
        .files()
        .into_keys()
        .filter(|path| path.starts_with("resources/js/"))
        .collect();

    let refused = skeleton.install(&app, &[]).await;
    let minijinja = skeleton.install(&app, &["--renderer", "minijinja"]).await;

    assert_eq!(refused.exit_code, 10, "{refused:?}");
    assert!(
        refused
            .stderr
            .contains("choose a renderer: --renderer inertia or --renderer minijinja"),
        "{refused:?}"
    );
    assert_eq!(minijinja.exit_code, 0, "{minijinja:?}");
    let files = skeleton.files();
    assert!(
        files.contains_key("resources/views/page.html"),
        "{minijinja:?}"
    );
    assert!(
        files.contains_key("resources/views/blocks/text.html"),
        "{minijinja:?}"
    );
    let scripts_after: Vec<String> = files
        .into_keys()
        .filter(|path| path.starts_with("resources/js/"))
        .collect();
    assert_eq!(scripts_after, scripts_before);
    let next = minijinja
        .stdout
        .split("Next steps:")
        .nth(1)
        .expect("the next steps");
    assert!(!next.contains("npm install"), "{minijinja:?}");
}

#[laravel::test]
async fn ac_install_14_an_existing_oxleaf_rs_is_never_changed() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    skeleton.write("src/oxleaf.rs", "// mine");

    let output = skeleton.install(&app, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(
        step_lines(&output.stdout).contains(&"unchanged oxleaf.rs src/oxleaf.rs"),
        "{output:?}"
    );
    assert_eq!(skeleton.read("src/oxleaf.rs"), "// mine");
}

#[laravel::test]
async fn ac_install_15_the_site_variable_takes_the_app_url_and_the_scaffold_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();
    skeleton.write(".env", "APP_NAME=Shop\nAPP_URL=https://shop.test\n");
    skeleton.write(
        ".env.example",
        "APP_URL=http://localhost:8000\nOXLEAF_SITE_SHOP_URL=https://example.test\n",
    );
    let example_before = skeleton.read(".env.example");

    let output = skeleton
        .install(&app, &["--site", "shop", "--locale", "nl"])
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(
        skeleton
            .read(".env")
            .ends_with("OXLEAF_SITE_SHOP_URL=https://shop.test\n"),
        "{}",
        skeleton.read(".env")
    );
    assert_eq!(skeleton.read(".env.example"), example_before);
    let registration = skeleton.read("src/oxleaf.rs");
    assert_eq!(
        registration.matches("group.site(").count(),
        1,
        "{registration}"
    );
    assert!(
        registration.contains("group.site(\"shop\", |site| site.name(\"Website\").locale(\"nl\"))"),
        "{registration}"
    );
}

#[laravel::test]
async fn ac_install_16_a_site_that_is_not_a_handle_exits_10() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::vue();

    let output = skeleton.install(&app, &["--site", "My Site"]).await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    assert!(
        output.stderr.contains("--site must be a handle"),
        "{output:?}"
    );
}

#[laravel::test]
async fn ac_install_17_a_react_app_gets_tsx_components_and_the_react_package() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let skeleton = Skeleton::react();

    let output = skeleton.install(&app, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let files = skeleton.files();
    assert!(
        files.contains_key("resources/js/pages/Page.tsx"),
        "{output:?}"
    );
    assert!(
        files.contains_key("resources/js/blocks/Text.tsx"),
        "{output:?}"
    );
    assert!(
        !files.keys().any(|path| path.ends_with(".vue")),
        "{:?}",
        files.keys()
    );
    let next = output
        .stdout
        .split("Next steps:")
        .nth(1)
        .expect("the next steps");
    assert!(next.contains("@oxleaf/react"), "{output:?}");
}

#[laravel::test]
async fn ac_install_27_the_first_administrator_of_the_starter_kit() {
    // The starter kit's own registration: the binary runs without `OXLEAF_FIXTURE`, against an
    // empty migrated database with the origins of its sites `en` and `nl` of the group `main`.
    let app = TestApp::builder()
        .configure(|ox| {
            ox.site_group("main", |group| {
                group.site("en", |site| site.locale("en"));
                group.site("nl", |site| site.locale("nl").prefix("/nl"));
            });
            for role in Role::defaults() {
                ox.role(role);
            }
        })
        .build()
        .await;

    let created = app
        .bin("starter")
        .args(&[
            "oxleaf:user",
            "--email",
            "first@oxleaf.test",
            "--name",
            "First",
            "--password-stdin",
        ])
        .stdin(&format!("{VALID_PASSWORD}\n"))
        .run()
        .await;
    let listed = app
        .bin("starter")
        .args(&["oxleaf:user:list", "--as", "first@oxleaf.test"])
        .run()
        .await;

    assert_eq!(created.exit_code, 0, "{created:?}");
    assert_eq!(listed.exit_code, 0, "{listed:?}");
    let page: Value = serde_json::from_str(listed.stdout.trim_end()).expect("one JSON object");
    let users = page["items"].as_array().expect("items");
    assert_eq!(users.len(), 1, "{page:#}");
    assert_eq!(users[0]["email"], "first@oxleaf.test", "{page:#}");
    let assignments = users[0]["assignments"].as_array().expect("assignments");
    assert_eq!(assignments.len(), 1, "{page:#}");
    assert_eq!(assignments[0]["role"], "administrator", "{page:#}");
    assert_eq!(
        assignments[0]["scope"],
        json!({ "site_group": "main" }),
        "{page:#}"
    );
}

#[laravel::test]
async fn an_app_whose_provider_is_the_installer_boots_and_runs_only_oxleaf_install() {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(OxleafServiceProvider::installer());
        })
        .create();
    app.boot()
        .await
        .expect("the app boots without any Oxleaf state");
    let skeleton = Skeleton::vue();

    let names: Vec<String> = app
        .scope(async || {
            laravel::console::commands()
                .get_subcommands()
                .map(|command| command.get_name().to_owned())
                .filter(|name| name.starts_with("oxleaf:"))
                .collect()
        })
        .await;
    let help = app.command_args(["oxleaf:install", "--help"]).await;
    let installed = app
        .command_args(["oxleaf:install", "--root", skeleton.root()])
        .await;

    assert_eq!(names, ["oxleaf:install"]);
    assert_eq!(help.exit_code(), 0, "{}", help.error_output());
    assert_eq!(installed.exit_code(), 0, "{}", installed.error_output());
    assert!(
        skeleton
            .read("src/app.rs")
            .contains("OxleafServiceProvider::new(crate::oxleaf::configure)")
    );
}

/// The Inertia scaffold of `oxleaf:install`, as the command writes it with the default options.
#[cfg(feature = "inertia")]
#[path = "../../src/install/scaffold/oxleaf_inertia.rs"]
mod scaffold_inertia;

#[cfg(feature = "inertia")]
#[laravel::test]
async fn the_inertia_scaffold_boots_with_one_type_one_block_and_one_site() {
    let app = TestApp::builder()
        .configure(scaffold_inertia::configure)
        .build()
        .await;

    let schema = app.resolve::<oxleaf::schema::SchemaDescription>();
    let types: Vec<&str> = schema
        .content_types()
        .iter()
        .map(|content_type| content_type.handle.as_str())
        .collect();
    let blocks: Vec<&str> = schema
        .blocks()
        .iter()
        .map(|block| block.handle.as_str())
        .collect();
    assert_eq!(types, ["page"]);
    assert_eq!(blocks, ["text"]);
    let sites = app.resolve::<SiteRegistry>();
    let site = sites.site("main").expect("the site main");
    assert_eq!(site.locale(), "en");
    assert_eq!(sites.sites().count(), 1);
}

/// The minijinja scaffold of `oxleaf:install`, as the command writes it with the default options.
#[cfg(feature = "minijinja")]
#[path = "../../src/install/scaffold/oxleaf_minijinja.rs"]
mod scaffold_minijinja;

/// The page and block views the minijinja scaffold writes.
#[cfg(feature = "minijinja")]
const SCAFFOLD_VIEWS: [(&str, &str); 2] = [
    (
        "page.html",
        include_str!("../../src/install/scaffold/page.html"),
    ),
    (
        "blocks/text.html",
        include_str!("../../src/install/scaffold/text.html"),
    ),
];

/// What a scaffold registers: its content types, blocks, site groups with their sites and
/// locales, the panels of `main` and the roles.
#[cfg(feature = "minijinja")]
fn scaffold_shape(app: &TestApp) -> Value {
    let schema = app.resolve::<oxleaf::schema::SchemaDescription>();
    let sites = app.resolve::<SiteRegistry>();
    let roles = app.resolve::<oxleaf::auth::Roles>();
    json!({
        "content_types": schema
            .content_types()
            .iter()
            .map(|content_type| content_type.handle.clone())
            .collect::<Vec<_>>(),
        "blocks": schema
            .blocks()
            .iter()
            .map(|block| block.handle.clone())
            .collect::<Vec<_>>(),
        "site_groups": sites
            .groups()
            .iter()
            .map(|group| json!({
                "handle": group.handle(),
                "sites": group
                    .sites()
                    .iter()
                    .map(|site| json!([site.handle(), site.locale()]))
                    .collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
        "panels": schema
            .panels("main")
            .iter()
            .map(|panel| panel.handle.clone())
            .collect::<Vec<_>>(),
        "roles": roles.iter().map(|role| role.handle().to_owned()).collect::<Vec<_>>(),
    })
}

/// `wes` creates a page of the scaffold on `main` and publishes it; returns its id.
#[cfg(feature = "minijinja")]
async fn publish_scaffold_page(
    app: &TestApp,
    parent: Option<Value>,
    slug: &str,
    fields: Value,
) -> Value {
    let wes = app.as_user("wes");
    let created = wes
        .dispatch_json(
            "leaf_create",
            json!({
                "content_type": "page",
                "site": "main",
                "parent": parent,
                "slug": slug,
                "fields": fields,
            }),
        )
        .await
        .expect("wes creates the page");
    wes.dispatch_json(
        "leaf_publish",
        json!({ "leaf": created["leaf"], "site": "main", "base_version": created["version"] }),
    )
    .await
    .expect("wes publishes the page");
    created["leaf"].clone()
}

#[cfg(feature = "inertia")]
#[cfg(feature = "minijinja")]
#[laravel::test]
async fn ac_install_18_both_scaffolds_boot_and_the_minijinja_one_renders_a_page() {
    let components = TestApp::builder()
        .configure(scaffold_inertia::configure)
        .build()
        .await;
    let templates = TestApp::builder()
        .configure(scaffold_minijinja::configure)
        .views(&SCAFFOLD_VIEWS)
        .user(oxleaf::testing::SeedUser {
            name: "Wes",
            email: "wes@scaffold.test",
            admin_language: "en",
            assignments: vec![("administrator", "main", None)],
        })
        .build()
        .await;

    let expected = json!({
        "content_types": ["page"],
        "blocks": ["text"],
        "site_groups": [{ "handle": "main", "sites": [["main", "en"]] }],
        "panels": ["pages"],
        "roles": ["administrator", "publisher", "editor", "translator", "viewer"],
    });
    assert_eq!(scaffold_shape(&components), expected);
    assert_eq!(scaffold_shape(&templates), expected);

    let home = publish_scaffold_page(&templates, None, "", json!({ "title": "Home" })).await;
    publish_scaffold_page(
        &templates,
        Some(home),
        "hello",
        json!({
            "title": "Hello",
            "blocks": [{
                "_type": "text",
                "body": { "type": "doc", "content": [{ "type": "paragraph", "content": [
                    { "type": "text", "text": "Hi" }
                ] }] }
            }]
        }),
    )
    .await;

    let response = templates.request("GET", "/hello").site("main").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
    let page = oxleaf::testing::HtmlPage::parse(&response.text());
    let headings = page.all("h1");
    assert_eq!(headings.len(), 1, "{}", response.text());
    assert_eq!(page.text(headings[0]), "Hello");
    let blocks: Vec<&str> = page
        .with_attr("data-oxleaf-block")
        .into_iter()
        .filter_map(|element| element.attr("data-oxleaf-block"))
        .collect();
    assert_eq!(blocks, ["text"], "{}", response.text());
}

#[laravel::test]
async fn ac_install_01_a_configured_app_has_the_commands_and_the_admin() {
    let app = harness_mini::builder().build().await;

    let names = app.command_names();
    let login = app
        .request("GET", "/admin/login")
        .admin_origin()
        .send()
        .await;

    for command in [
        "oxleaf:install",
        "oxleaf:user",
        "oxleaf:deploy",
        "oxleaf:types",
        "oxleaf:schema:diff",
        "oxleaf:content:migrate",
        "oxleaf:index:rebuild",
        "oxleaf:leaf:update",
        "oxleaf:mcp",
    ] {
        assert!(
            names.iter().any(|name| name == command),
            "{command}: {names:?}"
        );
    }
    assert_ne!(login.status, 404, "{}", login.text());
}

#[laravel::test]
async fn ac_install_02_the_installer_alone_has_no_admin_and_no_tables() {
    let database = EmptyDatabase::create().await;
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("DB_CONNECTION", database.connection),
            ("DATABASE_URL", database.url.as_str()),
        ])
        .with_providers(|providers| {
            providers.add(OxleafServiceProvider::installer());
        })
        .create();
    app.boot().await.expect("the app boots");

    let names: Vec<String> = app
        .scope(async || {
            laravel::console::commands()
                .get_subcommands()
                .map(|command| command.get_name().to_owned())
                .filter(|name| name.starts_with("oxleaf:"))
                .collect()
        })
        .await;
    let login = app.get("/admin/login").await;
    let mcp = app.post("/mcp").await;
    let migrate = app.command_args(["migrate", "--force"]).await;
    let mut created = Vec::new();
    for table in [
        "oxleaf_leaves",
        "oxleaf_users",
        "oxleaf_sessions",
        "oxleaf_assets",
        "oxleaf_redirects",
    ] {
        if app
            .scope(async || laravel::db::table(table).count().await)
            .await
            .is_ok()
        {
            created.push(table);
        }
    }
    app.resolve::<laravel::db::DatabaseManager>()
        .await
        .shutdown()
        .await;
    database.remove().await;

    assert_eq!(names, vec!["oxleaf:install".to_owned()]);
    assert_eq!(login.status(), 404);
    assert_eq!(mcp.status(), 404);
    assert_eq!(migrate.exit_code(), 0, "{}", migrate.error_output());
    assert!(created.is_empty(), "{created:?}");
}

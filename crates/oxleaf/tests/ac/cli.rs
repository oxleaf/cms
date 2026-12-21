//! CLI: the generated commands and the `oxleaf:` commands.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-CLI-23 is a static check
//! (`tests/harness/checks/actions.checks.ts`). Every test runs on both databases. The tests that
//! run the `starter` binary need `target/<profile>/starter`, which the gate `build` builds.

use oxleaf::action::{ActionRegistry, ReadRegistry, Source};
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{CommandOutput, Fixture, TestApp};
use serde_json::{Value, json};

use crate::action::Reports;
use crate::schemas::action_lab::{self, LabFlagClash};
use crate::schemas::action_lab_ext;
use crate::schemas::harness_mini;

#[laravel::test]
async fn ac_cli_24_no_operation_imports_or_names_craft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();
    let reads = app.resolve::<ReadRegistry>();

    let names: Vec<&str> = actions
        .all()
        .iter()
        .flat_map(|entry| [entry.meta.name, entry.meta.wire_name])
        .chain(
            reads
                .all()
                .iter()
                .flat_map(|entry| [entry.meta.name, entry.meta.struct_name]),
        )
        .collect();

    // The registries hold the actions and reads built so far, so the check cannot pass empty.
    assert!(names.contains(&"InviteUser"), "{names:?}");
    assert!(names.contains(&"audit_list"), "{names:?}");
    let importers: Vec<&&str> = names
        .iter()
        .filter(|name| {
            let name = name.to_lowercase();
            name.contains("import") || name.contains("craft")
        })
        .collect();
    assert!(importers.is_empty(), "{importers:?}");
}

#[laravel::test]
async fn ac_cli_28_an_input_field_named_like_a_common_flag_stops_the_boot() {
    let failure = TestApp::builder()
        .configure(|ox| {
            action_lab::configure(ox);
            ox.action::<LabFlagClash>();
        })
        .user(action_lab::lab_editor())
        .try_build()
        .await
        .err()
        .expect("the boot fails");

    assert!(
        failure
            .message
            .contains("input field collides with a common flag: flag_clash.as"),
        "{}",
        failure.message
    );
}

// AC-CLI-01 (every command) waits for the actions it runs. These tests carry no AC ID and run the
// same generator on `oxleaf:user:invite` and the reads, through the `starter` binary as the `cli`
// ACs do; the checks of the leaf commands are at the end of this file.

/// The assignment Editor on `demo`, as the CLI takes it.
const EDITOR_ON_DEMO: &str = r#"[{"role":"editor","scope":{"site_group":"demo"},"panels":"all"}]"#;

/// The one JSON line of an output stream.
#[track_caller]
pub(crate) fn one_json_line(text: &str) -> Value {
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "one line: {text:?}");
    assert!(text.ends_with('\n'), "a final newline: {text:?}");
    serde_json::from_str(lines[0]).unwrap_or_else(|error| panic!("{error}: {text:?}"))
}

/// The users `ada` lists.
async fn user_total(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("user_list", json!({}))
        .await
        .expect("ada lists the users")["total"]
        .as_u64()
        .expect("a total")
}

/// The newest audit entry, as JSON.
pub(crate) async fn newest_audit(app: &TestApp) -> Value {
    let page = app
        .resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page");
    serde_json::to_value(page.items.first().expect("an entry")).expect("serializes")
}

#[laravel::test]
async fn the_help_of_a_generated_command_needs_no_actor_and_names_its_flags() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:user:invite", "--help"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    for text in [
        "Invite a user",
        "user_invite",
        "--name",
        "--email",
        "--admin-language",
        "--assignments",
        "--as",
        "--input",
        "--json",
        "--help",
        "required",
        "default \"en\"",
    ] {
        assert!(output.stdout.contains(text), "{text}: {}", output.stdout);
    }
}

#[laravel::test]
async fn ac_cli_02_the_help_of_each_fixed_command_exits_0() {
    const COMMANDS: [&str; 10] = [
        "oxleaf:install",
        "oxleaf:make:block",
        "oxleaf:make:content-type",
        "oxleaf:user",
        "oxleaf:types",
        "oxleaf:schema:diff",
        "oxleaf:schema:snapshot",
        "oxleaf:content:migrate",
        "oxleaf:index:rebuild",
        "oxleaf:mcp",
    ];
    let app = TestApp::fixture(Fixture::Ux).await;

    for command in COMMANDS {
        let output = app.bin("starter").args(&[command, "--help"]).run().await;

        assert_eq!(output.exit_code, 0, "{command}: {output:?}");
    }
}

#[laravel::test]
async fn make_requires_a_name_without_a_prompt_in_automation() {
    let app = TestApp::fixture(Fixture::Ux).await;
    for command in ["oxleaf:make:block", "oxleaf:make:content-type"] {
        let output = app.command(&[command, "--dry-run", "--json"]).await;
        assert_eq!(output.exit_code, 2, "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let refusal = one_json_line(&output.stdout);
        assert_eq!(refusal["dry_run"], true);
        assert!(refusal["error"].as_str().unwrap().contains("PascalCase"));

        let output = app.command(&[command, "--no-interaction"]).await;
        assert_eq!(output.exit_code, 2, "{output:?}");
        assert!(output.stderr.contains("PascalCase"), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
    }
}

#[laravel::test]
async fn a_command_without_cli_is_not_generated() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:password:change", "--help"])
        .run()
        .await;

    assert_ne!(output.exit_code, 0, "{output:?}");
}

#[laravel::test]
async fn the_app_has_one_command_per_entry_with_cli_and_the_commands_of_this_slice() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let names = app.command_names();
    let oxleaf: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| name.starts_with("oxleaf:"))
        .collect();

    assert_eq!(
        oxleaf,
        [
            "oxleaf:account:update",
            "oxleaf:admin:contract",
            "oxleaf:asset:create",
            "oxleaf:asset:delete",
            "oxleaf:asset:get",
            "oxleaf:asset:list",
            "oxleaf:asset:move",
            "oxleaf:asset:restore",
            "oxleaf:asset:update",
            "oxleaf:asset:usages",
            "oxleaf:assets:transforms",
            "oxleaf:audit:get",
            "oxleaf:audit:list",
            "oxleaf:catalogue",
            "oxleaf:content:migrate",
            "oxleaf:deploy",
            "oxleaf:embed:resolve",
            "oxleaf:extension:list",
            "oxleaf:fixture:ids",
            "oxleaf:fixture:load",
            "oxleaf:fixture:reset",
            "oxleaf:fixture:snapshot",
            "oxleaf:folder:create",
            "oxleaf:folder:delete",
            "oxleaf:folder:list",
            "oxleaf:index:rebuild",
            "oxleaf:install",
            "oxleaf:invitation:resend",
            "oxleaf:leaf:create",
            "oxleaf:leaf:delete",
            "oxleaf:leaf:disable",
            "oxleaf:leaf:enable",
            "oxleaf:leaf:get",
            "oxleaf:leaf:list",
            "oxleaf:leaf:move",
            "oxleaf:leaf:publish",
            "oxleaf:leaf:reorder",
            "oxleaf:leaf:restore",
            "oxleaf:leaf:schedule",
            "oxleaf:leaf:search",
            "oxleaf:leaf:translate",
            "oxleaf:leaf:unpublish",
            "oxleaf:leaf:unschedule",
            "oxleaf:leaf:update",
            "oxleaf:leaf:usages",
            "oxleaf:make:block",
            "oxleaf:make:content-type",
            "oxleaf:mcp",
            "oxleaf:move:preview",
            "oxleaf:redirect:create",
            "oxleaf:redirect:delete",
            "oxleaf:redirect:list",
            "oxleaf:redirect:update",
            "oxleaf:revision:get",
            "oxleaf:revision:list",
            "oxleaf:revision:restore",
            "oxleaf:role:get",
            "oxleaf:role:list",
            "oxleaf:schema:describe",
            "oxleaf:schema:diff",
            "oxleaf:schema:snapshot",
            "oxleaf:storage:stats",
            "oxleaf:strings:check",
            "oxleaf:strings:extract",
            "oxleaf:strings:missing",
            "oxleaf:token:create",
            "oxleaf:token:list",
            "oxleaf:token:revoke",
            "oxleaf:trash:empty",
            "oxleaf:trash:list",
            "oxleaf:tree:list",
            "oxleaf:types",
            "oxleaf:upload:url",
            "oxleaf:user",
            "oxleaf:user:deactivate",
            "oxleaf:user:get",
            "oxleaf:user:invite",
            "oxleaf:user:list",
            "oxleaf:user:reactivate",
            "oxleaf:user:update",
        ]
    );
    // Every entry with `meta.cli` has its command, and no other entry has one.
    let actions = app.resolve::<ActionRegistry>();
    let reads = app.resolve::<ReadRegistry>();
    let generated = actions
        .all()
        .iter()
        .map(|entry| (entry.meta.wire_name, entry.meta.cli))
        .chain(
            reads
                .all()
                .iter()
                .map(|entry| (entry.meta.name, entry.meta.cli)),
        );
    for (wire_name, cli) in generated {
        let (resource, verb) = wire_name.rsplit_once('_').expect("a verb");
        let command = format!("oxleaf:{}:{verb}", resource.replace('_', "-"));
        assert_eq!(oxleaf.contains(&command.as_str()), cli, "{command}");
    }
}

#[laravel::test]
async fn a_flag_that_is_no_field_exits_2_with_its_pointer_and_changes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "ada@oxleaf.test",
            "--name",
            "X",
            "--email",
            "x@oxleaf.test",
            "--assignments",
            EDITOR_ON_DEMO,
            "--colour",
            "blue",
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 2, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "invalid_input");
    let issue = &error["error"]["issues"][0];
    assert_eq!(issue["pointer"], "/colour");
    assert_eq!(issue["code"], "unknown_field");
    assert_eq!(user_total(&app).await, 8);
}

#[laravel::test]
async fn an_actor_who_is_unknown_or_not_active_exits_3_with_one_message() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut lines = Vec::new();

    for actor in ["dirk@oxleaf.test", "ivy@oxleaf.test", "nobody@oxleaf.test"] {
        let output = app
            .bin("starter")
            .args(&[
                "oxleaf:user:invite",
                "--as",
                actor,
                "--name",
                "X",
                "--email",
                "x@oxleaf.test",
                "--assignments",
                EDITOR_ON_DEMO,
            ])
            .run()
            .await;
        assert_eq!(output.exit_code, 3, "{actor}: {output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(
            one_json_line(&output.stderr)["error"]["kind"],
            "unauthenticated"
        );
        lines.push(output.stderr);
    }

    assert_eq!(lines[0], lines[1]);
    assert_eq!(lines[1], lines[2]);
    assert_eq!(user_total(&app).await, 8);
}

#[laravel::test]
async fn without_an_actor_a_command_says_how_to_pass_one() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app.bin("starter").args(&["oxleaf:user:list"]).run().await;

    assert_eq!(output.exit_code, 3, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(
        error,
        json!({ "error": {
            "kind": "unauthenticated",
            "message": "No actor. Pass --as <email> or set OXLEAF_TOKEN.",
        } })
    );

    // A token that does not exist answers with the message of every other failure.
    let token = app
        .bin("starter")
        .args(&["oxleaf:user:list"])
        .env(
            "OXLEAF_TOKEN",
            "oxl_unknownTokenUnknownTokenUnknownTokenUnknownT",
        )
        .run()
        .await;
    assert_eq!(token.exit_code, 3, "{token:?}");
    assert_eq!(
        one_json_line(&token.stderr)["error"]["message"],
        "The principal is not authenticated."
    );
}

#[laravel::test]
async fn ac_cli_21_token_create_prints_the_secret_and_a_token_may_not_run_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let command = [
        "oxleaf:token:create",
        "--name",
        "CI bot",
        "--scopes",
        r#"{"demo-en":["view"]}"#,
    ];

    let by_eddie = app
        .bin("starter")
        .args(
            &[
                &command[..1],
                &["--as", "eddie@oxleaf.test"][..],
                &command[1..],
            ]
            .concat(),
        )
        .run()
        .await;
    let by_token = app
        .bin("starter")
        .args(&command)
        .env("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)
        .run()
        .await;

    assert_eq!(by_eddie.exit_code, 0, "{by_eddie:?}");
    assert!(by_eddie.stderr.is_empty(), "{by_eddie:?}");
    let created = one_json_line(&by_eddie.stdout);
    assert!(
        created["secret"]
            .as_str()
            .is_some_and(|secret| secret.starts_with("oxl_")),
        "{created}"
    );
    assert_eq!(created["expires_at"], "2026-12-31T12:00:00Z");
    assert_eq!(by_token.exit_code, 4, "{by_token:?}");
    assert!(by_token.stdout.is_empty(), "{by_token:?}");
    let error = one_json_line(&by_token.stderr);
    assert_eq!(error["error"]["kind"], "permission_denied");
    assert_eq!(error["error"]["reason"], "user_only");
}

#[laravel::test]
async fn as_wins_over_oxleaf_token() {
    // The rule of AC-CLI-07 on the command of another action.
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:token:create",
            "--as",
            "eddie@oxleaf.test",
            "--name",
            "Both given",
            "--scopes",
            r#"{"demo-en":["view"]}"#,
        ])
        .env("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "token_created");
    assert_eq!(entry["source"], "cli");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], json!(app.id("user.eddie")));
    // The token was not even checked: its last use is the seeded one.
    let tokens = app
        .as_user("paula")
        .read_json("token_list", json!({}))
        .await
        .expect("paula lists her tokens");
    assert_eq!(tokens["items"][0]["last_used_at"], "2026-11-27T07:15:00Z");
}

#[laravel::test]
async fn oxleaf_token_runs_as_its_token_and_a_revoked_or_expired_one_exits_3() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = async |app: &TestApp| {
        app.bin("starter")
            .args(&["oxleaf:schema:describe"])
            .env("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)
            .run()
            .await
    };

    let valid = run(&app).await;
    assert_eq!(valid.exit_code, 0, "{valid:?}");
    assert!(valid.stderr.is_empty(), "{valid:?}");
    let described = one_json_line(&valid.stdout);
    assert!(described.is_object(), "{described}");
    // The token authenticated as on /mcp: its use is stored.
    let tokens = app
        .as_user("paula")
        .read_json("token_list", json!({}))
        .await
        .expect("paula lists her tokens");
    assert_eq!(tokens["items"][0]["last_used_at"], "2026-12-01T12:00:00Z");

    app.clock()
        .set("2026-12-26T12:00:00Z".parse().expect("a time"));
    let expired = run(&app).await;
    app.clock()
        .set("2026-12-01T12:00:00Z".parse().expect("a time"));
    app.as_user("paula")
        .dispatch_json(
            "token_revoke",
            json!({ "token": app.id("token.contentAgent").to_string() }),
        )
        .await
        .expect("paula revokes her token");
    let revoked = run(&app).await;

    for output in [&expired, &revoked] {
        assert_eq!(output.exit_code, 3, "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(
            one_json_line(&output.stderr),
            json!({ "error": {
                "kind": "unauthenticated",
                "message": "The principal is not authenticated.",
            } })
        );
    }
}

#[laravel::test]
async fn a_generated_action_command_dispatches_as_the_user_with_the_source_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "ADA@oxleaf.test",
            "--name",
            "Xavier",
            "--email",
            "x@oxleaf.test",
            "--admin-language",
            "nl",
            "--assignments",
            EDITOR_ON_DEMO,
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let invited = one_json_line(&output.stdout);
    let user = invited["user"].as_str().expect("the new user");
    let detail = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": user }))
        .await
        .expect("ada reads the user");
    assert_eq!(detail["status"], "invited");
    assert_eq!(detail["admin_language"], "nl");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["action"], "InviteUser");
    assert_eq!(entry["source"], "cli");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], json!(app.id("user.ada")));
}

#[laravel::test]
async fn a_generated_read_command_runs_the_read_and_keeps_its_exit_codes() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let list = app
        .bin("starter")
        .args(&[
            "oxleaf:user:list",
            "--as",
            "ada@oxleaf.test",
            "--per-page",
            "3",
        ])
        .run()
        .await;
    assert_eq!(list.exit_code, 0, "{list:?}");
    assert!(list.stderr.is_empty(), "{list:?}");
    let page = one_json_line(&list.stdout);
    assert_eq!(page["total"], 8);
    assert_eq!(page["per_page"], 3);
    assert_eq!(page["items"].as_array().map(Vec::len), Some(3));

    let denied = app
        .bin("starter")
        .args(&["oxleaf:user:list", "--as", "eddie@oxleaf.test"])
        .run()
        .await;
    assert_eq!(denied.exit_code, 4, "{denied:?}");
    assert_eq!(
        one_json_line(&denied.stderr)["error"]["kind"],
        "permission_denied"
    );

    let missing = app
        .bin("starter")
        .args(&[
            "oxleaf:user:get",
            "--as",
            "ada@oxleaf.test",
            "--user",
            "00000000-0000-4000-8000-00000000abcd",
        ])
        .run()
        .await;
    assert_eq!(missing.exit_code, 5, "{missing:?}");
    let error = one_json_line(&missing.stderr);
    assert_eq!(error["error"]["kind"], "not_found");
    assert_eq!(error["error"]["resource"], "user");

    // A value of the wrong type goes to the dispatcher, which refuses it as every channel does.
    let wrong = app
        .bin("starter")
        .args(&[
            "oxleaf:user:list",
            "--as",
            "ada@oxleaf.test",
            "--page",
            "first",
        ])
        .run()
        .await;
    assert_eq!(wrong.exit_code, 2, "{wrong:?}");
    let issue = &one_json_line(&wrong.stderr)["error"]["issues"][0];
    assert_eq!(issue["pointer"], "/page");
    assert_eq!(issue["code"], "type");
}

#[laravel::test]
async fn input_comes_from_a_file_standard_input_and_flags_and_bad_input_exits_2() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let file = app.asset_root().join("invite.json");
    std::fs::write(
        &file,
        json!({
            "name": "From the file",
            "email": "file@oxleaf.test",
            "assignments": [{ "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }],
        })
        .to_string(),
    )
    .expect("the file is written");
    let at_file = format!("@{}", file.display());

    // A flag replaces the key of `--input`.
    let flagged = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "ada@oxleaf.test",
            "--input",
            &at_file,
            "--name",
            "From the flag",
        ])
        .run()
        .await;
    assert_eq!(flagged.exit_code, 0, "{flagged:?}");
    let user = one_json_line(&flagged.stdout)["user"].clone();
    let detail = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": user }))
        .await
        .expect("ada reads the user");
    assert_eq!(detail["name"], "From the flag");
    assert_eq!(detail["email"], "file@oxleaf.test");

    let piped = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "ada@oxleaf.test",
            "--input",
            "-",
        ])
        .stdin(
            &json!({ "name": "From stdin", "email": "stdin@oxleaf.test", "assignments": [
                { "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }
            ] })
            .to_string(),
        )
        .run()
        .await;
    assert_eq!(piped.exit_code, 0, "{piped:?}");
    assert_eq!(user_total(&app).await, 10);

    let not_an_object = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "ada@oxleaf.test",
            "--input",
            "[1]",
        ])
        .run()
        .await;
    assert_eq!(not_an_object.exit_code, 2, "{not_an_object:?}");
    assert_eq!(
        one_json_line(&not_an_object.stderr)["error"]["issues"][0]["pointer"],
        ""
    );

    let twice = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "ada@oxleaf.test",
            "--name",
            "Y",
            "--email",
            "y@oxleaf.test",
            "--email",
            "z@oxleaf.test",
            "--assignments",
            EDITOR_ON_DEMO,
        ])
        .run()
        .await;
    assert_eq!(twice.exit_code, 2, "{twice:?}");
    let error = one_json_line(&twice.stderr);
    assert_eq!(error["error"]["kind"], "invalid_input");
    assert_eq!(error["error"]["issues"][0]["pointer"], "/email");
    assert_eq!(user_total(&app).await, 10);
}

#[laravel::test]
async fn a_generated_command_runs_in_the_apps_process_with_the_registrations_test_actions() {
    let app = action_lab::app().await;
    let note = action_lab::note().to_string();
    let before = action_lab::version(&app).await;

    let output = app
        .command(&[
            "oxleaf:note:touch",
            "--as",
            "lab-editor@oxleaf.test",
            "--leaf",
            &note,
            "--site",
            action_lab::SITE,
            "--mode",
            "ok",
            // Compact also when the test runs on a terminal.
            "--json",
        ])
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let state = one_json_line(&output.stdout);
    assert_eq!(state["version"], before.get() + 1);
    let log = app.write_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].source, Source::Cli);

    let refused = app
        .command(&[
            "oxleaf:note:touch",
            "--as",
            "lab-editor@oxleaf.test",
            "--leaf",
            &note,
            "--site",
            action_lab::SITE,
            "--mode",
            "loud",
            "--json",
        ])
        .await;
    assert_eq!(refused.exit_code, 2, "{refused:?}");
    let issue = &one_json_line(&refused.stderr)["error"]["issues"][0];
    assert_eq!(issue["pointer"], "/mode");
    assert_eq!(issue["code"], "enum");
    assert_eq!(app.write_log().len(), 1);
}

#[laravel::test]
async fn a_failed_database_logs_its_cause_once_and_the_cli_prints_internal_error() {
    let reports = Reports::default();
    let app = harness_mini::builder()
        .errors(reports.record())
        .build()
        .await;
    // Without the users' table, looking up the actor of `--as` and creating a user both fail.
    app.database()
        .query("ALTER TABLE oxleaf_users RENAME TO oxleaf_users_gone", &[])
        .await;
    reports.take();
    let internal = json!({ "error": { "kind": "internal", "message": "Internal error." } });

    let commands: [&[&str]; 2] = [
        &["oxleaf:user:list", "--as", "uma@lab.test"],
        &[
            "oxleaf:user",
            "--email",
            "new@lab.test",
            "--name",
            "New Lab",
            "--role",
            "all",
            "--invite",
        ],
    ];

    for command in commands {
        let output = app.command(command).await;
        assert_eq!(output.exit_code, 1, "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(one_json_line(&output.stderr), internal);
        // The cause goes to the log once, by Oxleaf, and never to the output.
        let logged = reports.take();
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert!(
            logged[0].starts_with("oxleaf: internal error: ") && logged[0].contains("oxleaf_users"),
            "{logged:?}"
        );
        assert!(!output.stderr.contains("oxleaf_users"), "{output:?}");
    }
    app.database()
        .query("ALTER TABLE oxleaf_users_gone RENAME TO oxleaf_users", &[])
        .await;
}

#[laravel::test]
#[should_panic(expected = "fixture app binary not found: ")]
async fn a_missing_fixture_app_binary_names_the_gate_that_builds_it() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.bin("no-such-app").run().await;
}

#[laravel::test]
async fn the_binary_runs_on_the_apps_database_and_clock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .advance(std::time::Duration::from_secs(24 * 3600));

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user",
            "--email",
            "later@oxleaf.test",
            "--name",
            "Later",
            "--invite",
            "--json",
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let user = one_json_line(&output.stdout)["user"].clone();
    let detail = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": user }))
        .await
        .expect("the user is in the test's database");
    assert_eq!(detail["invitation"]["expires_at"], "2026-12-09T12:00:00Z");
}

#[laravel::test]
async fn the_fixture_commands_need_test_mode() {
    let app = harness_mini::builder()
        .env("OXLEAF_TEST_MODE", "0")
        .build()
        .await;

    for command in [
        &["oxleaf:fixture:load", "ux"][..],
        &["oxleaf:fixture:snapshot"],
        &["oxleaf:fixture:reset"],
        &["oxleaf:fixture:ids"],
    ] {
        let output = app.command(command).await;
        assert_eq!(output.exit_code, 13, "{command:?}: {output:?}");
        assert_eq!(output.stderr, "test mode is off\n", "{command:?}");
    }
}

#[laravel::test]
async fn fixture_ids_prints_writes_and_checks_the_id_map() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let map = oxleaf::testing::ux::fixture_ids_json();

    let printed = app.command(&["oxleaf:fixture:ids"]).await;
    assert_eq!(printed.exit_code, 0, "{printed:?}");
    assert_eq!(printed.stdout, map);

    let file = app.asset_root().join("ids.json");
    let path = file.to_string_lossy().into_owned();
    let written = app.command(&["oxleaf:fixture:ids", "--out", &path]).await;
    assert_eq!(written.exit_code, 0, "{written:?}");
    assert_eq!(std::fs::read_to_string(&file).expect("written"), map);

    let same = app.command(&["oxleaf:fixture:ids", "--check", &path]).await;
    assert_eq!(same.exit_code, 0, "{same:?}");

    std::fs::write(&file, "{}\n").expect("rewritten");
    let differ = app.command(&["oxleaf:fixture:ids", "--check", &path]).await;
    assert_eq!(differ.exit_code, 10, "{differ:?}");
    assert_eq!(differ.stderr, format!("fixture ids differ: {path}\n"));
}

#[laravel::test]
async fn fixture_reset_restores_the_snapshot_and_fixture_snapshot_replaces_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let invite = |email: &'static str| {
        json!({ "name": "Snap", "email": email, "assignments": [
            { "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }
        ] })
    };
    app.as_user("ada")
        .dispatch_json("user_invite", invite("first@oxleaf.test"))
        .await
        .expect("ada invites");
    assert_eq!(user_total(&app).await, 9);

    let reset = app.command(&["oxleaf:fixture:reset"]).await;
    assert_eq!(reset.exit_code, 0, "{reset:?}");
    assert_eq!(reset.stdout, "reset\n");
    assert_eq!(user_total(&app).await, 8);

    app.as_user("ada")
        .dispatch_json("user_invite", invite("second@oxleaf.test"))
        .await
        .expect("ada invites");
    let snapshot = app.command(&["oxleaf:fixture:snapshot"]).await;
    assert_eq!(snapshot.exit_code, 0, "{snapshot:?}");
    assert_eq!(snapshot.stdout, "snapshot written\n");
    app.as_user("ada")
        .dispatch_json("user_invite", invite("third@oxleaf.test"))
        .await
        .expect("ada invites");
    assert_eq!(app.command(&["oxleaf:fixture:reset"]).await.exit_code, 0);
    assert_eq!(user_total(&app).await, 9);
}

#[laravel::test]
async fn fixture_reset_without_a_snapshot_exits_10() {
    let app = harness_mini::builder().build().await;

    let output = app.command(&["oxleaf:fixture:reset"]).await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    assert_eq!(output.stderr, "no fixture snapshot\n");
}

#[laravel::test]
async fn fixture_load_loads_a_seed_into_an_empty_database_once() {
    let app = TestApp::builder()
        .configure(oxleaf::testing::ux::configure)
        .build()
        .await;

    let loaded = app.command(&["oxleaf:fixture:load", "ux"]).await;
    assert_eq!(loaded.exit_code, 0, "{loaded:?}");
    // The library's five assets and the one in the trash.
    assert_eq!(loaded.stdout, "loaded ux: 44 leaves, 6 assets, 8 users\n");
    let current = app.command(&["oxleaf:index:rebuild", "--check"]).await;
    assert_eq!(current.exit_code, 0, "{current:?}");
    assert_eq!(current.stdout, "indexes are current\n");

    let again = app.command(&["oxleaf:fixture:load", "ux"]).await;
    assert_eq!(again.exit_code, 11, "{again:?}");
    assert!(
        again.stderr.contains("the database is not empty"),
        "{again:?}"
    );

    let unknown = app.command(&["oxleaf:fixture:load", "nope"]).await;
    assert_eq!(unknown.exit_code, 2, "{unknown:?}");
    assert_eq!(unknown.stderr, "unknown seed: nope\n");
}

#[laravel::test]
async fn fixture_load_of_a_seed_that_does_not_fit_stores_nothing() {
    // `HarnessMini` without its user: an empty database whose schema has none of the seed's
    // content types, sites or roles.
    let app = TestApp::builder()
        .configure(harness_mini::configure)
        .build()
        .await;

    let output = app.command(&["oxleaf:fixture:load", "ux"]).await;

    assert_eq!(output.exit_code, 12, "{output:?}");
    assert!(
        output
            .stderr
            .starts_with("seed does not fit this app's schema: "),
        "{output:?}"
    );
    assert_eq!(app.database().count("oxleaf_leaves").await, 0);
    assert_eq!(app.database().count("oxleaf_users").await, 0);
}

// The leaf commands through the `starter` binary: `oxleaf:leaf:update`, `oxleaf:leaf:create`,
// `oxleaf:leaf:get`, `oxleaf:tree:list` and `oxleaf:leaf:usages`. Their standard streams are pipes.
// AC-CLI-25 runs `oxleaf:leaf:delete`, which waits for `DeleteLeaf`.

/// The UUID of a symbolic name of the UX seed, as a flag value.
fn id(app: &TestApp, name: &str) -> String {
    app.id(name).to_string()
}

/// `leaf_get` of a leaf of the UX fixture on a site, as `user`.
async fn leaf_get(app: &TestApp, user: &str, leaf: &str, site: &str) -> Value {
    app.as_user(user)
        .read_json("leaf_get", json!({ "leaf": id(app, leaf), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {leaf} on {site}: {error}"))
}

/// "The current version": the working draft's version of a leaf of the UX fixture on a site, as
/// `user` reads it with `leaf_get`.
pub(crate) async fn current_version(app: &TestApp, user: &str, leaf: &str, site: &str) -> u64 {
    leaf_get(app, user, leaf, site).await["version"]
        .as_u64()
        .expect("a version")
}

/// `oxleaf:leaf:update` of a leaf of the UX fixture on a site at `v` with the JSON text `fields`,
/// with `--as <actor>` after the command name when there is an actor.
pub(crate) fn leaf_update_args(
    app: &TestApp,
    actor: Option<&str>,
    leaf: &str,
    site: &str,
    v: u64,
    fields: &str,
) -> Vec<String> {
    let mut args = vec!["oxleaf:leaf:update".to_owned()];
    if let Some(actor) = actor {
        args.extend(["--as".to_owned(), actor.to_owned()]);
    }
    args.extend([
        "--leaf".to_owned(),
        id(app, leaf),
        "--site".to_owned(),
        site.to_owned(),
        "--base-version".to_owned(),
        v.to_string(),
        "--fields".to_owned(),
        fields.to_owned(),
    ]);
    args
}

/// The command of AC-CLI-03 with `actor`: `leaf.contact` (`demo-en`) titled "Contact us" at `v`.
fn contact_us(app: &TestApp, actor: Option<&str>, v: u64) -> Vec<String> {
    leaf_update_args(
        app,
        actor,
        "leaf.contact",
        "demo-en",
        v,
        r#"{"title":"Contact us"}"#,
    )
}

/// Runs `starter` with `args` and the environment values `env`.
pub(crate) async fn starter(app: &TestApp, args: &[String], env: &[(&str, &str)]) -> CommandOutput {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut command = app.bin("starter").args(&args);
    for (key, value) in env {
        command = command.env(key, value);
    }
    command.run().await
}

/// The number of audit entries.
async fn audit_total(app: &TestApp) -> u64 {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
        .total
}

/// The first issue of the `invalid_input` error on standard error, as (pointer, code).
#[track_caller]
fn first_issue(stderr: &str) -> (String, String) {
    let error = one_json_line(stderr);
    assert_eq!(error["error"]["kind"], "invalid_input", "{error}");
    let issue = &error["error"]["issues"][0];
    (
        issue["pointer"].as_str().expect("a pointer").to_owned(),
        issue["code"].as_str().expect("a code").to_owned(),
    )
}

#[laravel::test]
async fn ac_cli_03_leaf_update_as_a_user_prints_one_compact_line_and_is_audited_as_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let output = starter(&app, &contact_us(&app, Some("eddie@oxleaf.test"), v), &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let saved = one_json_line(&output.stdout);
    // Standard output is a pipe, so the line is the compact form.
    assert_eq!(
        output.stdout.trim_end(),
        serde_json::to_string(&saved).expect("serializes"),
        "{output:?}"
    );
    assert_eq!(saved["version"], v + 1, "{saved}");
    assert_eq!(saved["synced_sites"], json!([]), "{saved}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "updated", "{entry:#}");
    assert_eq!(entry["source"], "cli");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], json!(app.id("user.eddie")));
}

#[laravel::test]
async fn ac_cli_04_leaf_update_with_oxleaf_token_runs_as_the_token_with_the_source_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "paula", "leaf.helloOxleaf", "demo-en").await;
    let args = leaf_update_args(
        &app,
        None,
        "leaf.helloOxleaf",
        "demo-en",
        v,
        r#"{"summary":"From the CLI."}"#,
    );

    let output = starter(&app, &args, &[("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "updated", "{entry:#}");
    assert_eq!(entry["source"], "cli");
    assert_eq!(entry["actor"]["kind"], "token");
    assert_eq!(entry["actor"]["token"], json!(app.id("token.contentAgent")));
    assert_eq!(entry["actor"]["user"], json!(app.id("user.paula")));
}

#[laravel::test]
async fn ac_cli_05_leaf_update_without_an_actor_exits_3_and_changes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.contact", "demo-en").await;

    let output = starter(&app, &contact_us(&app, None, v), &[]).await;

    assert_eq!(output.exit_code, 3, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        one_json_line(&output.stderr)["error"]["kind"],
        "unauthenticated"
    );
    assert_eq!(
        current_version(&app, "ada", "leaf.contact", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_cli_06_an_actor_who_cannot_sign_in_or_does_not_exist_gets_one_answer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.contact", "demo-en").await;
    let mut lines = Vec::new();

    for actor in ["dirk@oxleaf.test", "ivy@oxleaf.test", "nobody@oxleaf.test"] {
        let output = starter(&app, &contact_us(&app, Some(actor), v), &[]).await;
        assert_eq!(output.exit_code, 3, "{actor}: {output:?}");
        assert_eq!(
            one_json_line(&output.stderr)["error"]["kind"],
            "unauthenticated",
            "{actor}"
        );
        lines.push(output.stderr);
    }

    assert_eq!(lines[0], lines[1]);
    assert_eq!(lines[1], lines[2]);
    assert_eq!(
        current_version(&app, "ada", "leaf.contact", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_cli_07_as_wins_over_oxleaf_token_on_leaf_update() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.contact", "demo-en").await;

    let output = starter(
        &app,
        &contact_us(&app, Some("ada@oxleaf.test"), v),
        &[("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)],
    )
    .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "updated", "{entry:#}");
    assert_eq!(entry["source"], "cli");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], json!(app.id("user.ada")));
}

#[laravel::test]
async fn ac_cli_08_the_same_leaf_update_again_is_stale_and_exits_6() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let command = contact_us(&app, Some("eddie@oxleaf.test"), v);
    let first = starter(&app, &command, &[]).await;
    assert_eq!(first.exit_code, 0, "{first:?}");

    let again = starter(&app, &command, &[]).await;

    assert_eq!(again.exit_code, 6, "{again:?}");
    assert!(again.stdout.is_empty(), "{again:?}");
    let error = one_json_line(&again.stderr);
    assert_eq!(error["error"]["kind"], "stale_version", "{error}");
    assert_eq!(error["error"]["current_version"], v + 1, "{error}");
}

#[laravel::test]
async fn ac_cli_10_leaf_get_of_an_unknown_leaf_exits_5_with_resource_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args = [
        "oxleaf:leaf:get",
        "--as",
        "ada@oxleaf.test",
        "--leaf",
        "00000000-0000-4000-8000-00000000abcd",
        "--site",
        "demo-en",
    ]
    .map(str::to_owned);

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 5, "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "not_found", "{error}");
    assert_eq!(error["error"]["resource"], "leaf", "{error}");
}

#[laravel::test]
async fn ac_cli_11_fields_from_a_file_with_a_title_too_long_exit_7_with_the_problem() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let file = app.asset_root().join("long-title.json");
    std::fs::write(&file, json!({ "title": "a".repeat(121) }).to_string())
        .expect("the file is written");
    let fields = format!("@{}", file.display());
    let args = leaf_update_args(
        &app,
        Some("eddie@oxleaf.test"),
        "leaf.contact",
        "demo-en",
        v,
        &fields,
    );

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 7, "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "validation_failed", "{error}");
    assert_eq!(
        error["error"]["problems"],
        json!([{ "path": "title", "key": "validation.maxLength", "args": { "max": 120 }, "tier": "save" }])
    );
    assert_eq!(
        current_version(&app, "eddie", "leaf.contact", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_cli_12_an_unknown_flag_on_leaf_update_exits_2_with_its_pointer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let mut args = contact_us(&app, Some("eddie@oxleaf.test"), v);
    args.extend(["--colour".to_owned(), "blue".to_owned()]);

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 2, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "invalid_input", "{error}");
    let issues = error["error"]["issues"].as_array().expect("issues");
    assert!(
        issues
            .iter()
            .any(|issue| issue["pointer"] == "/colour" && issue["code"] == "unknown_field"),
        "{error}"
    );
    assert_eq!(
        current_version(&app, "eddie", "leaf.contact", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_cli_13_leaf_update_reads_its_input_from_standard_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let input = json!({
        "leaf": id(&app, "leaf.contact"),
        "site": "demo-en",
        "base_version": v,
        "fields": { "title": "From stdin" },
    });

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:leaf:update",
            "--as",
            "eddie@oxleaf.test",
            "--input",
            "-",
        ])
        .stdin(&input.to_string())
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let detail = leaf_get(&app, "eddie", "leaf.contact", "demo-en").await;
    assert_eq!(detail["fields"]["title"], "From stdin");
}

#[laravel::test]
async fn ac_cli_14_a_field_flag_replaces_the_key_of_an_input_file() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let file = app.asset_root().join("update.json");
    std::fs::write(
        &file,
        json!({
            "leaf": id(&app, "leaf.contact"),
            "site": "demo-en",
            "base_version": v,
            "fields": { "title": "From the file" },
        })
        .to_string(),
    )
    .expect("the file is written");
    let at_file = format!("@{}", file.display());

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:leaf:update",
            "--as",
            "eddie@oxleaf.test",
            "--input",
            &at_file,
            "--fields",
            r#"{"title":"From the flag"}"#,
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let detail = leaf_get(&app, "eddie", "leaf.contact", "demo-en").await;
    assert_eq!(detail["fields"]["title"], "From the flag");
    assert_eq!(detail["version"], v + 1);
}

#[laravel::test]
async fn ac_cli_15_leaf_get_of_the_live_variant_prints_it_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args = [
        "oxleaf:leaf:get",
        "--as",
        "eddie@oxleaf.test",
        "--leaf",
        id(&app, "leaf.helloOxleaf").as_str(),
        "--site",
        "demo-en",
        "--variant",
        "live",
    ]
    .map(str::to_owned);

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let detail = one_json_line(&output.stdout);
    assert_eq!(
        detail["fields"]["summary"], "Our first article.",
        "{detail:#}"
    );
    assert_eq!(detail["status"], "changed", "{detail:#}");
    assert_eq!(audit_total(&app).await, 10);
}

#[laravel::test]
async fn ac_cli_16_leaf_get_outside_the_readers_sites_exits_4() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args = [
        "oxleaf:leaf:get",
        "--as",
        "tess@oxleaf.test",
        "--leaf",
        id(&app, "leaf.bHome").as_str(),
        "--site",
        "brand-b-en",
    ]
    .map(str::to_owned);

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 4, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        one_json_line(&output.stderr)["error"]["kind"],
        "permission_denied"
    );
}

#[laravel::test]
async fn ac_cli_17_the_help_of_leaf_update_lists_every_field_flag_without_an_actor() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = starter(
        &app,
        &["oxleaf:leaf:update".to_owned(), "--help".to_owned()],
        &[],
    )
    .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    for flag in [
        "--leaf",
        "--site",
        "--base-version",
        "--fields",
        "--slug",
        "--autosave-run",
        "--as",
        "--input",
        "--json",
    ] {
        assert!(output.stdout.contains(flag), "{flag}: {}", output.stdout);
    }
}

#[laravel::test]
async fn ac_cli_22_leaf_create_prints_the_new_draft_with_its_slug_and_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args = [
        "oxleaf:leaf:create",
        "--as",
        "ada@oxleaf.test",
        "--site",
        "demo-en",
        "--content-type",
        "page",
        "--parent",
        id(&app, "leaf.home").as_str(),
        "--fields",
        r#"{"title":"New page"}"#,
    ]
    .map(str::to_owned);

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let saved = one_json_line(&output.stdout);
    assert_eq!(saved["status"], "draft", "{saved}");
    assert_eq!(saved["version"], 1, "{saved}");
    assert_eq!(saved["slug"], "new-page", "{saved}");
    assert_eq!(saved["path"], "/new-page", "{saved}");
}

#[laravel::test]
async fn ac_cli_27_input_that_is_no_object_and_a_flag_given_twice_exit_2() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let not_an_object = [
        "oxleaf:leaf:update",
        "--as",
        "eddie@oxleaf.test",
        "--input",
        "[1]",
    ]
    .map(str::to_owned);
    let mut twice = contact_us(&app, Some("eddie@oxleaf.test"), v);
    twice.extend(["--site".to_owned(), "demo-en".to_owned()]);

    let array = starter(&app, &not_an_object, &[]).await;
    let repeated = starter(&app, &twice, &[]).await;

    assert_eq!(array.exit_code, 2, "{array:?}");
    assert_eq!(repeated.exit_code, 2, "{repeated:?}");
    assert_eq!(first_issue(&array.stderr).0, "");
    assert_eq!(first_issue(&repeated.stderr).0, "/site");
    assert_eq!(
        current_version(&app, "eddie", "leaf.contact", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn tree_list_and_leaf_usages_print_what_their_reads_answer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let news = id(&app, "leaf.news");
    let product = id(&app, "leaf.catProduct");

    let tree = starter(
        &app,
        &[
            "oxleaf:tree:list",
            "--as",
            "ada@oxleaf.test",
            "--site",
            "demo-en",
            "--parent",
            news.as_str(),
        ]
        .map(str::to_owned),
        &[],
    )
    .await;
    let usages = starter(
        &app,
        &[
            "oxleaf:leaf:usages",
            "--as",
            "ada@oxleaf.test",
            "--leaf",
            product.as_str(),
        ]
        .map(str::to_owned),
        &[],
    )
    .await;

    assert_eq!(tree.exit_code, 0, "{tree:?}");
    assert!(tree.stderr.is_empty(), "{tree:?}");
    let page = one_json_line(&tree.stdout);
    assert_eq!(page["total"], 25, "{page:#}");
    let read = app
        .as_user("ada")
        .read_json("tree_list", json!({ "site": "demo-en", "parent": news }))
        .await
        .expect("ada lists the news");
    assert_eq!(page, read);
    assert_eq!(usages.exit_code, 0, "{usages:?}");
    assert!(usages.stderr.is_empty(), "{usages:?}");
    let found = one_json_line(&usages.stdout);
    assert!(
        found["total"].as_u64().is_some_and(|total| total >= 2),
        "{found:#}"
    );
    let read = app
        .as_user("ada")
        .read_json("leaf_usages", json!({ "leaf": product }))
        .await
        .expect("ada reads the usages");
    assert_eq!(found, read);
}

#[laravel::test]
async fn leaf_search_and_leaf_list_print_what_their_reads_answer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let filters = format!(r#"{{"category":"{}"}}"#, id(&app, "leaf.catProduct"));

    let search = starter(
        &app,
        &[
            "oxleaf:leaf:search",
            "--as",
            "nora@oxleaf.test",
            "--site",
            "demo-en",
            "--scope",
            "picker",
            "--content-types",
            r#"["category"]"#,
        ]
        .map(str::to_owned),
        &[],
    )
    .await;
    let list = starter(
        &app,
        &[
            "oxleaf:leaf:list",
            "--as",
            "ada@oxleaf.test",
            "--site",
            "demo-en",
            "--panel",
            "news",
            "--filters",
            filters.as_str(),
            "--per-page",
            "1",
        ]
        .map(str::to_owned),
        &[],
    )
    .await;
    let refused = starter(
        &app,
        &[
            "oxleaf:leaf:list",
            "--as",
            "nora@oxleaf.test",
            "--site",
            "demo-en",
            "--panel",
            "categories",
        ]
        .map(str::to_owned),
        &[],
    )
    .await;

    assert_eq!(search.exit_code, 0, "{search:?}");
    assert!(search.stderr.is_empty(), "{search:?}");
    let found = one_json_line(&search.stdout);
    assert_eq!(found["total"], 3, "{found:#}");
    let read = app
        .as_user("nora")
        .read_json(
            "leaf_search",
            json!({ "site": "demo-en", "scope": "picker", "content_types": ["category"] }),
        )
        .await
        .expect("nora may reference the leaves of demo");
    assert_eq!(found, read);
    assert_eq!(list.exit_code, 0, "{list:?}");
    assert!(list.stderr.is_empty(), "{list:?}");
    let page = one_json_line(&list.stdout);
    assert_eq!(page["total"], 2, "{page:#}");
    let read = app
        .as_user("ada")
        .read_json(
            "leaf_list",
            json!({
                "site": "demo-en",
                "panel": "news",
                "filters": { "category": id(&app, "leaf.catProduct") },
                "per_page": 1
            }),
        )
        .await
        .expect("ada holds the news panel");
    assert_eq!(page, read);
    assert_eq!(refused.exit_code, 4, "{refused:?}");
    assert!(refused.stdout.is_empty(), "{refused:?}");
    assert_eq!(
        one_json_line(&refused.stderr)["error"]["kind"],
        "permission_denied"
    );
}

#[laravel::test]
async fn ac_cli_29_an_extensions_actions_and_reads_get_generated_commands() {
    let app = action_lab_ext::app().await;

    let created = app
        .command(&[
            "oxleaf:kit-stamp:create",
            "--as",
            "lab-editor@oxleaf.test",
            "--label",
            "First",
        ])
        .await;
    assert_eq!(created.exit_code, 0, "{created:?}");
    assert_eq!(created.stderr, "", "{created:?}");
    let stamp = one_json_line(&created.stdout);
    assert_eq!(stamp["label"], "First", "{stamp}");
    let id = stamp["stamp"].as_str().expect("the stamp's id").to_owned();

    let listed = app
        .command(&["oxleaf:kit-stamp:list", "--as", "lab-editor@oxleaf.test"])
        .await;
    assert_eq!(listed.exit_code, 0, "{listed:?}");
    let page = one_json_line(&listed.stdout);
    assert_eq!(page["total"], 1, "{page}");

    let refunded = app
        .command(&[
            "oxleaf:kit-stamp:refund",
            "--as",
            "lab-editor@oxleaf.test",
            "--stamp",
            &id,
        ])
        .await;
    assert_eq!(refunded.exit_code, 0, "{refunded:?}");
    assert_eq!(one_json_line(&refunded.stdout)["stamp"], id.as_str());

    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "kit.stamp_refunded", "{entry:#}");
    assert_eq!(entry["source"], "cli", "{entry:#}");
}

#[laravel::test]
async fn ac_cli_30_extension_list_has_its_command() {
    let app = action_lab_ext::app().await;

    let output = app
        .command(&["oxleaf:extension:list", "--as", "lab-nobody@oxleaf.test"])
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(output.stderr, "", "{output:?}");
    let printed = one_json_line(&output.stdout);
    let read = app
        .as_user("lab-nobody")
        .read_json("extension_list", json!({}))
        .await
        .expect("lab-nobody lists the extensions");
    assert_eq!(printed["items"], read["items"], "{printed:#}");
    let items = printed["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{printed:#}");
    assert_eq!(items[0]["namespace"], "kit");
    assert_eq!(items[0]["tables"], json!(["kit_stamps"]));
}

#[laravel::test]
async fn ac_cli_09_leaf_publish_by_an_editor_exits_4_with_the_permission() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    let args = [
        "oxleaf:leaf:publish".to_owned(),
        "--as".to_owned(),
        "eddie@oxleaf.test".to_owned(),
        "--leaf".to_owned(),
        id(&app, "leaf.contact"),
        "--site".to_owned(),
        "demo-en".to_owned(),
        "--base-version".to_owned(),
        v.to_string(),
    ];

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 4, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "permission_denied", "{error}");
    assert_eq!(error["error"]["permission"], "publish", "{error}");
    assert_eq!(
        leaf_get(&app, "ada", "leaf.contact", "demo-en").await["status"],
        "draft"
    );
}

#[laravel::test]
async fn leaf_publish_and_leaf_schedule_run_through_the_cli_as_a_publisher() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "paula", "leaf.contact", "demo-en").await;
    let contact = id(&app, "leaf.contact");
    let common = |command: &str| {
        vec![
            command.to_owned(),
            "--as".to_owned(),
            "paula@oxleaf.test".to_owned(),
            "--leaf".to_owned(),
            contact.clone(),
            "--site".to_owned(),
            "demo-en".to_owned(),
            "--base-version".to_owned(),
            v.to_string(),
        ]
    };
    let mut schedule = common("oxleaf:leaf:schedule");
    schedule.extend(["--publish-at".to_owned(), "2026-12-10T09:00:00Z".to_owned()]);

    let scheduled = starter(&app, &schedule, &[]).await;
    let published = starter(&app, &common("oxleaf:leaf:publish"), &[]).await;

    assert_eq!(scheduled.exit_code, 0, "{scheduled:?}");
    let state = one_json_line(&scheduled.stdout);
    assert_eq!(state["status"], "scheduled", "{state}");
    assert_eq!(state["schedule"]["publish_at"], "2026-12-10T09:00:00Z");
    assert_eq!(published.exit_code, 0, "{published:?}");
    let state = one_json_line(&published.stdout);
    assert_eq!(state["status"], "published", "{state}");
    assert_eq!(state["revision"], 3);
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["source"], "cli");
    assert_eq!(entry["details"]["superseded_schedule"], true);
}

/// The audit log's length, read without an actor.
async fn audit_length(app: &TestApp) -> u64 {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
        .total
}

/// The catalogue the command prints, in the test's process.
async fn catalogue(app: &TestApp) -> Value {
    let output = app.command(&["oxleaf:catalogue"]).await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(output.stderr, "", "{output:?}");
    one_json_line(&output.stdout)
}

/// The item of `list` whose `key` is `value`.
fn item<'a>(list: &'a Value, key: &str, value: &str) -> &'a Value {
    list.as_array()
        .expect("a list")
        .iter()
        .find(|item| item[key] == value)
        .unwrap_or_else(|| panic!("no item with {key} {value:?}"))
}

#[laravel::test]
async fn ac_cli_31_the_catalogue_prints_the_registries_without_an_actor_or_a_write() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let audit_before = audit_length(&app).await;
    let writes_before = app.write_log().len();

    let printed = catalogue(&app).await;
    let help = app.command(&["oxleaf:catalogue", "--help"]).await;

    assert_eq!(help.exit_code, 0, "{help:?}");
    let keys: Vec<&str> = printed
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        ["actions", "commands", "oxleaf", "reads"],
        "{keys:?}"
    );
    assert_eq!(printed["oxleaf"], env!("CARGO_PKG_VERSION"));

    let actions = app.resolve::<ActionRegistry>();
    let listed = printed["actions"].as_array().expect("actions");
    assert_eq!(listed.len(), actions.all().len());
    for (item, entry) in listed.iter().zip(actions.all()) {
        assert_eq!(item["wire_name"], entry.meta.wire_name);
        assert_eq!(item["title"], entry.meta.title);
        assert_eq!(item["description"], entry.meta.description);
        assert_eq!(
            item["input_schema"], entry.input_schema,
            "{}",
            entry.meta.wire_name
        );
        assert_eq!(
            item["output_schema"], entry.output_schema,
            "{}",
            entry.meta.wire_name
        );
    }
    let reads = app.resolve::<ReadRegistry>();
    let listed = printed["reads"].as_array().expect("reads");
    assert_eq!(listed.len(), reads.all().len());
    for (item, entry) in listed.iter().zip(reads.all()) {
        assert_eq!(item["wire_name"], entry.meta.name);
        assert_eq!(item["title"], entry.meta.title);
        assert_eq!(item["description"], entry.meta.description);
        assert_eq!(
            item["input_schema"], entry.input_schema,
            "{}",
            entry.meta.name
        );
        assert_eq!(
            item["output_schema"], entry.output_schema,
            "{}",
            entry.meta.name
        );
    }
    let update = item(&printed["actions"], "wire_name", "leaf_update");
    assert_eq!(update["command"], "oxleaf:leaf:update");
    assert_eq!(update["mcp_tool"], "leaf_update");
    assert_eq!(update["namespace"], Value::Null);
    assert_eq!(update["needs"], json!(["leaf.edit", "leaf.translate"]));

    assert_eq!(audit_length(&app).await, audit_before);
    assert_eq!(app.write_log().len(), writes_before);
}

#[laravel::test]
async fn ac_cli_32_the_catalogue_lists_every_oxleaf_command_sorted_with_its_entry() {
    // The commands of the CLI's command table that are not generated from an entry.
    const FIXED: &[&str] = &[
        "oxleaf:install",
        "oxleaf:make:block",
        "oxleaf:make:content-type",
        "oxleaf:user",
        "oxleaf:types",
        "oxleaf:schema:diff",
        "oxleaf:schema:snapshot",
        "oxleaf:content:migrate",
        "oxleaf:index:rebuild",
        "oxleaf:storage:stats",
        "oxleaf:strings:check",
        "oxleaf:strings:extract",
        "oxleaf:assets:transforms",
        "oxleaf:deploy",
        "oxleaf:fixture:load",
        "oxleaf:fixture:snapshot",
        "oxleaf:fixture:reset",
        "oxleaf:fixture:ids",
        "oxleaf:admin:contract",
        "oxleaf:mcp",
        "oxleaf:catalogue",
        "oxleaf:leaf:update",
    ];
    let app = TestApp::fixture(Fixture::Ux).await;

    let printed = catalogue(&app).await;

    let commands = printed["commands"].as_array().expect("commands");
    let names: Vec<&str> = commands
        .iter()
        .map(|command| command["name"].as_str().expect("a name"))
        .collect();
    let mut sorted = names.clone();
    sorted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    assert_eq!(names, sorted);
    assert!(
        names.iter().all(|name| name.starts_with("oxleaf:")),
        "{names:?}"
    );
    // Every `oxleaf:` command the app registers, the generated ones included, and no other.
    let registered: Vec<String> = app
        .command_names()
        .into_iter()
        .filter(|name| name.starts_with("oxleaf:"))
        .collect();
    let mut listed: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    listed.sort();
    assert_eq!(listed, registered);
    for name in FIXED
        .iter()
        .filter(|name| registered.iter().any(|known| known == *name))
    {
        assert!(names.contains(name), "{name}: {names:?}");
    }
    for name in ["oxleaf:catalogue", "oxleaf:mcp", "oxleaf:types"] {
        assert_eq!(
            item(&printed["commands"], "name", name)["entry"],
            Value::Null,
            "{name}"
        );
    }
    assert_eq!(
        item(&printed["commands"], "name", "oxleaf:leaf:update")["entry"],
        "leaf_update"
    );
    for command in commands {
        assert!(
            command["description"]
                .as_str()
                .is_some_and(|description| !description.is_empty()),
            "{command}"
        );
    }
    for list in ["actions", "reads"] {
        for entry in printed[list].as_array().expect("a list") {
            if let Some(command) = entry["command"].as_str() {
                assert!(names.contains(&command), "{list}: {command}");
            }
        }
    }
}

#[laravel::test]
async fn ac_cli_33_the_catalogue_lists_an_extensions_entries_and_commands() {
    let app = action_lab_ext::app().await;

    let printed = catalogue(&app).await;

    let create = item(&printed["actions"], "wire_name", "kit_stamp_create");
    assert_eq!(create["namespace"], "kit");
    assert_eq!(create["command"], "oxleaf:kit-stamp:create");
    assert_eq!(
        item(&printed["reads"], "wire_name", "kit_stamp_list")["namespace"],
        "kit"
    );
    assert_eq!(
        item(&printed["commands"], "name", "oxleaf:kit-stamp:create")["entry"],
        "kit_stamp_create"
    );
}

/// The action commands and the read commands of the CLI, as the CLI lists them.
const ACTION_COMMANDS: [&str; 33] = [
    "oxleaf:leaf:create",
    "oxleaf:leaf:update",
    "oxleaf:leaf:publish",
    "oxleaf:leaf:unpublish",
    "oxleaf:leaf:schedule",
    "oxleaf:leaf:unschedule",
    "oxleaf:leaf:translate",
    "oxleaf:leaf:move",
    "oxleaf:leaf:reorder",
    "oxleaf:leaf:enable",
    "oxleaf:leaf:disable",
    "oxleaf:leaf:delete",
    "oxleaf:leaf:restore",
    "oxleaf:revision:restore",
    "oxleaf:trash:empty",
    "oxleaf:asset:create",
    "oxleaf:asset:update",
    "oxleaf:asset:move",
    "oxleaf:asset:delete",
    "oxleaf:asset:restore",
    "oxleaf:folder:create",
    "oxleaf:folder:delete",
    "oxleaf:redirect:create",
    "oxleaf:redirect:update",
    "oxleaf:redirect:delete",
    "oxleaf:user:invite",
    "oxleaf:user:update",
    "oxleaf:user:deactivate",
    "oxleaf:user:reactivate",
    "oxleaf:invitation:resend",
    "oxleaf:account:update",
    "oxleaf:token:create",
    "oxleaf:token:revoke",
];

const READ_COMMANDS: [&str; 26] = [
    "oxleaf:schema:describe",
    "oxleaf:leaf:get",
    "oxleaf:leaf:search",
    "oxleaf:leaf:list",
    "oxleaf:leaf:usages",
    "oxleaf:tree:list",
    "oxleaf:revision:list",
    "oxleaf:revision:get",
    "oxleaf:move:preview",
    "oxleaf:asset:list",
    "oxleaf:asset:get",
    "oxleaf:asset:usages",
    "oxleaf:folder:list",
    "oxleaf:upload:url",
    "oxleaf:redirect:list",
    "oxleaf:trash:list",
    "oxleaf:user:list",
    "oxleaf:user:get",
    "oxleaf:role:list",
    "oxleaf:role:get",
    "oxleaf:token:list",
    "oxleaf:audit:list",
    "oxleaf:audit:get",
    "oxleaf:extension:list",
    "oxleaf:strings:missing",
    "oxleaf:embed:resolve",
];

#[laravel::test]
async fn ac_cli_01_every_action_and_read_command_answers_help_with_its_wire_name() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for command in ACTION_COMMANDS.iter().chain(&READ_COMMANDS) {
        let output = app.bin("starter").args(&[command, "--help"]).run().await;

        assert_eq!(output.exit_code, 0, "{command}: {output:?}");
        let wire = command
            .strip_prefix("oxleaf:")
            .expect("an oxleaf command")
            .replace(['-', ':'], "_");
        assert!(output.stdout.contains(&wire), "{command}: {output:?}");
    }
    let password = app
        .bin("starter")
        .args(&["oxleaf:password:change", "--help"])
        .run()
        .await;
    assert_ne!(password.exit_code, 0, "{password:?}");
}

#[laravel::test]
async fn ac_cli_18_an_administrator_empties_the_trash_through_the_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:trash:empty", "--as", "ada@oxleaf.test"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(one_json_line(&output.stdout)["count"], 2, "{output:?}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "trash_emptied", "{entry:#}");
    assert_eq!(entry["source"], "cli", "{entry:#}");
}

#[laravel::test]
async fn ac_cli_19_a_token_may_not_empty_the_trash_through_the_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = app
        .as_user("ada")
        .dispatch_json(
            "token_create",
            json!({
                "name": "CLI bot",
                "scopes": { "demo-en": ["view", "edit", "publish", "delete"] },
            }),
        )
        .await
        .expect("ada creates the token");
    let secret = created["secret"].as_str().expect("a secret").to_owned();

    let output = starter(
        &app,
        &["oxleaf:trash:empty".to_owned()],
        &[("OXLEAF_TOKEN", &secret)],
    )
    .await;

    assert_eq!(output.exit_code, 4, "{output:?}");
    assert_eq!(
        one_json_line(&output.stderr)["error"]["reason"],
        "user_only",
        "{output:?}"
    );
    let trash = crate::bin::trash_ids(&app, "ada").await;
    assert!(
        trash.contains(&app.id("leaf.oldPromo").to_string()),
        "{trash:?}"
    );
    assert!(
        trash.contains(&app.id("asset.oldBanner").to_string()),
        "{trash:?}"
    );
}

#[laravel::test]
async fn ac_cli_25_the_delete_command_exits_6_for_a_used_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let product = app.id("leaf.catProduct").to_string();

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:leaf:delete",
            "--as",
            "paula@oxleaf.test",
            "--leaf",
            &product,
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 6, "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "in_use", "{error:#}");
    assert!(
        error["error"]["total"].as_u64().expect("a total") >= 2,
        "{error:#}"
    );
    assert!(
        app.as_user("ada")
            .read_json("leaf_get", json!({ "leaf": product, "site": "demo-en" }))
            .await
            .is_ok()
    );
}

#[laravel::test]
async fn ac_cli_26_the_commands_of_other_areas_answer_help() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for command in [
        "oxleaf:storage:stats",
        "oxleaf:assets:transforms",
        "oxleaf:deploy",
        "oxleaf:fixture:load",
        "oxleaf:fixture:snapshot",
        "oxleaf:fixture:reset",
        "oxleaf:fixture:ids",
        "oxleaf:admin:contract",
    ] {
        let output = app.bin("starter").args(&[command, "--help"]).run().await;

        assert_eq!(output.exit_code, 0, "{command}: {}", output.stderr);
    }
}

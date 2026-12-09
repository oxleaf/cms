//! STRUCT: structural changes: `MoveLeaf` and `ReorderLeaf`, their permission, their audit entries
//! and events, and what `EnableLeaf` and `DisableLeaf` keep of a localization's lifecycle.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: a move and a reorder that change nothing, the order of the checks, a leaf and a parent
//! in the trash, the errors and redirect count of `move_preview`, and the registry entries,
//! commands and tools of the two actions; they carry no AC ID. Every test runs on both databases.

use oxleaf::action::{ActionRegistry, ErrorData, Principal};
use oxleaf::auth::{AssignmentInput, CreateToken, PanelLimit, Scope, UpdateUser};
use oxleaf::id::UserId;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::publish::{audit_count, events_named, get, id, newest_entry};
use crate::revision::revision_count;

/// `MoveLeaf` as a user: a leaf of the UX fixture under a parent of the UX fixture (`None`: no
/// `parent`), with more input members.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn move_as(
    app: &TestApp,
    user: &str,
    leaf: &str,
    parent: Option<&str>,
    more: Value,
) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("leaf_move", move_input(leaf, parent, more))
        .await
}

/// The JSON input of a `MoveLeaf`.
fn move_input(leaf: &str, parent: Option<&str>, more: Value) -> Value {
    let mut input = json!({ "leaf": id(leaf) });
    if let Some(parent) = parent {
        input["parent"] = Value::from(id(parent));
    }
    input
        .as_object_mut()
        .expect("an object")
        .extend(more.as_object().expect("an object").clone());
    input
}

/// `ReorderLeaf` as a user: a leaf of the UX fixture to a position.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn reorder_as(
    app: &TestApp,
    user: &str,
    leaf: &str,
    position: Value,
) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json(
            "leaf_reorder",
            json!({ "leaf": id(leaf), "position": position }),
        )
        .await
}

/// The symbolic names of the children of `leaf.home` on a site, in order.
async fn home_children(app: &TestApp, site: &str) -> Vec<String> {
    const NAMES: [&str; 8] = [
        "leaf.about",
        "leaf.services",
        "leaf.contact",
        "leaf.spring",
        "leaf.longPage",
        "leaf.news",
        "leaf.categories",
        "leaf.team",
    ];
    app.as_user("ada")
        .read_json(
            "tree_list",
            json!({ "site": site, "parent": id("leaf.home"), "per_page": 200 }),
        )
        .await
        .expect("ada lists the children of home")["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            let leaf = item["leaf"].as_str().expect("a leaf id");
            NAMES
                .iter()
                .find(|name| id(name) == leaf)
                .map_or_else(|| leaf.to_owned(), |name| (*name).to_owned())
        })
        .collect()
}

/// The user id of a user of the UX fixture.
fn user(name: &str) -> UserId {
    UserId::from_uuid(fixture_id(name)).expect("never nil")
}

/// `ada` replaces the assignments of a user of the UX fixture with one Publisher assignment.
async fn make_publisher(app: &TestApp, name: &str, scope: Scope, panels: PanelLimit) {
    let version = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": id(name) }))
        .await
        .expect("ada reads the user")["version"]
        .clone();
    app.as_user("ada")
        .dispatch(UpdateUser {
            user: user(name),
            base_version: serde_json::from_value(version).expect("a version"),
            name: None,
            admin_language: None,
            assignments: Some(vec![AssignmentInput {
                role: "publisher".to_owned(),
                scope,
                panels,
            }]),
        })
        .await
        .unwrap_or_else(|error| panic!("ada changes the assignments of {name}: {error}"));
}

/// The reason of a `NotAllowedHere` or `Conflict` error.
#[track_caller]
fn reason(error: &Error, kind: ErrorKind) -> String {
    assert_eq!(error.kind, kind, "{error}");
    match &error.data {
        ErrorData::NotAllowedHere { reason, .. } | ErrorData::Conflict { reason, .. } => {
            reason.clone()
        }
        other => panic!("no reason: {other:?}"),
    }
}

#[laravel::test]
async fn ac_struct_03_moving_a_leaf_that_was_never_published_changes_no_public_path() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = move_as(
        &app,
        "paula",
        "leaf.contact",
        Some("leaf.services"),
        json!({}),
    )
    .await
    .expect("paula moves contact");

    assert_eq!(output["redirects_created"], 0, "{output:#}");
    assert_eq!(output["changes"], json!([]));
    assert_eq!(
        get(&app, "leaf.contact", "demo-en").await["path"],
        "/services/contact"
    );
}

#[laravel::test]
async fn ac_struct_04_an_editor_may_not_move() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = move_as(&app, "eddie", "leaf.team", Some("leaf.home"), json!({}))
        .await
        .expect_err("eddie holds no move");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(
        get(&app, "leaf.team", "demo-en").await["path"],
        "/about/team"
    );
}

#[laravel::test]
async fn ac_struct_05_a_move_needs_move_on_every_site_where_the_subtree_is_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    make_publisher(
        &app,
        "user.paula",
        Scope::Site("demo-en".to_owned()),
        PanelLimit::All,
    )
    .await;

    let about = move_as(
        &app,
        "paula",
        "leaf.about",
        Some("leaf.services"),
        json!({}),
    )
    .await;
    let team = move_as(&app, "paula", "leaf.team", Some("leaf.home"), json!({})).await;

    let error = about.expect_err("about is enabled on demo-nl too");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    team.expect("team is enabled on demo-en only");
    assert_eq!(get(&app, "leaf.about", "demo-en").await["path"], "/about");
    assert_eq!(get(&app, "leaf.team", "demo-en").await["path"], "/team");
}

#[laravel::test]
async fn ac_struct_06_the_new_parent_must_be_inside_the_panels_of_a_panel_limited_mover() {
    let app = TestApp::fixture(Fixture::Ux).await;
    make_publisher(
        &app,
        "user.nora",
        Scope::SiteGroup("demo".to_owned()),
        PanelLimit::Only(vec!["news".to_owned()]),
    )
    .await;
    let before = get(&app, "leaf.helloOxleaf", "demo-en").await["path"].clone();

    let error = move_as(
        &app,
        "nora",
        "leaf.helloOxleaf",
        Some("leaf.about"),
        json!({}),
    )
    .await
    .expect_err("about is outside the news panel");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(
        get(&app, "leaf.helloOxleaf", "demo-en").await["path"],
        before
    );
    assert_eq!(before, "/news/hello-oxleaf");
}

#[laravel::test]
async fn ac_struct_07_a_move_inside_the_panels_of_a_panel_limited_mover_succeeds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    make_publisher(
        &app,
        "user.nora",
        Scope::SiteGroup("demo".to_owned()),
        PanelLimit::Only(vec!["pages".to_owned()]),
    )
    .await;

    move_as(&app, "nora", "leaf.team", Some("leaf.services"), json!({}))
        .await
        .expect("team and services are in the pages panel");

    assert_eq!(
        get(&app, "leaf.team", "demo-en").await["path"],
        "/services/team"
    );
}

#[laravel::test]
async fn ac_struct_08_a_token_never_moves_or_reorders() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let all = json!(["view", "edit", "publish", "delete"]);
    let created = app
        .as_user("ada")
        .dispatch(CreateToken {
            name: "Tree bot".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(
                json!({ "demo-en": all, "demo-nl": all, "brand-b-en": all }),
            )
            .expect("scopes"),
        })
        .await
        .expect("ada creates the token");
    let token = app.as_principal(Principal::mcp(created.token, user("user.ada")));

    let moved = token
        .dispatch_json(
            "leaf_move",
            move_input("leaf.team", Some("leaf.home"), json!({})),
        )
        .await
        .expect_err("a token holds no move");
    let reordered = token
        .dispatch_json(
            "leaf_reorder",
            json!({ "leaf": id("leaf.contact"), "position": "first" }),
        )
        .await
        .expect_err("a token holds no move");

    assert_eq!(moved.kind, ErrorKind::PermissionDenied, "{moved}");
    assert_eq!(reordered.kind, ErrorKind::PermissionDenied, "{reordered}");
    assert_eq!(
        get(&app, "leaf.team", "demo-en").await["path"],
        "/about/team"
    );
}

#[laravel::test]
async fn ac_struct_09_a_reorder_is_group_wide_audited_without_a_site_and_emits_its_event() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let path = get(&app, "leaf.contact", "demo-en").await["path"].clone();

    let output = reorder_as(
        &app,
        "paula",
        "leaf.contact",
        json!({ "before": id("leaf.services") }),
    )
    .await
    .expect("paula reorders contact");

    assert_eq!(
        home_children(&app, "demo-en").await[..3],
        ["leaf.about", "leaf.contact", "leaf.services"]
    );
    let nl = home_children(&app, "demo-nl").await;
    let place = |name: &str| nl.iter().position(|child| child == name);
    assert!(place("leaf.contact") < place("leaf.services"), "{nl:?}");
    assert_eq!(get(&app, "leaf.contact", "demo-en").await["path"], path);
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "reordered", "{entry:#}");
    assert_eq!(entry["site"], Value::Null, "{entry:#}");
    let events = events_named(&app, "LeafReordered");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["leaf"], id("leaf.contact"));
    assert_eq!(events[0]["parent"], id("leaf.home"));
    assert_eq!(
        output,
        json!({ "leaf": id("leaf.contact"), "parent": id("leaf.home"), "index": 1 })
    );
}

#[laravel::test]
async fn ac_struct_10_an_editor_and_a_translator_may_not_reorder() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = home_children(&app, "demo-en").await;

    let eddie = reorder_as(&app, "eddie", "leaf.contact", json!("first"))
        .await
        .expect_err("eddie holds no move");
    let tess = reorder_as(&app, "tess", "leaf.contact", json!("first"))
        .await
        .expect_err("tess holds no move");

    assert_eq!(eddie.kind, ErrorKind::PermissionDenied, "{eddie}");
    assert_eq!(tess.kind, ErrorKind::PermissionDenied, "{tess}");
    assert_eq!(home_children(&app, "demo-en").await, before);
}

#[laravel::test]
async fn ac_struct_11_a_reorder_next_to_a_leaf_that_is_no_sibling_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = reorder_as(
        &app,
        "paula",
        "leaf.contact",
        json!({ "after": id("leaf.team") }),
    )
    .await
    .expect_err("team is no child of home");

    assert_eq!(reason(&error, ErrorKind::NotAllowedHere), "not_a_sibling");
}

#[laravel::test]
async fn ac_struct_13_a_move_uses_the_current_slug_and_keeps_a_pending_slug_pending() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let version = get(&app, "leaf.services", "demo-en").await["version"].clone();
    app.as_user("paula")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.services"), "site": "demo-en", "base_version": version,
                "slug": "what-we-do",
            }),
        )
        .await
        .expect("paula saves a pending slug");

    move_as(
        &app,
        "paula",
        "leaf.services",
        Some("leaf.about"),
        json!({}),
    )
    .await
    .expect("paula moves services");

    let services = get(&app, "leaf.services", "demo-en").await;
    assert_eq!(services["path"], "/about/services", "{services:#}");
    assert_eq!(services["slug"], "what-we-do");
}

#[laravel::test]
async fn ac_struct_01_a_move_changes_the_path_and_order_only_and_redirects_the_old_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = get(&app, "leaf.team", "demo-en").await;
    let revisions = revision_count(&app, "leaf.team", "demo-en").await;

    let output = move_as(&app, "paula", "leaf.team", Some("leaf.home"), json!({}))
        .await
        .expect("paula moves team");

    assert_eq!(output["redirects_created"], 1, "{output:#}");
    assert_eq!(
        output["changes"],
        json!([{ "site": "demo-en", "leaf": id("leaf.team"), "from": "/about/team", "to": "/team" }])
    );
    assert_eq!(output["leaf"], id("leaf.team"));
    assert_eq!(output["parent"], id("leaf.home"));
    let after = get(&app, "leaf.team", "demo-en").await;
    assert_eq!(after["path"], "/team", "{after:#}");
    assert_eq!(after["status"], "published");
    assert_eq!(after["version"], before["version"]);
    assert_eq!(
        revision_count(&app, "leaf.team", "demo-en").await,
        revisions
    );
    let order = home_children(&app, "demo-en").await;
    assert_eq!(order[order.len() - 2..], ["leaf.categories", "leaf.team"]);
}

#[laravel::test]
async fn ac_struct_14_a_move_is_audited_group_wide_and_emits_leaf_moved() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let output = move_as(&app, "paula", "leaf.team", Some("leaf.home"), json!({}))
        .await
        .expect("paula moves team");

    let total = audit_count(&app).await;
    let entry = newest_entry(&app).await;

    assert_eq!(total, 11);
    assert_eq!(entry["code"], "moved", "{entry:#}");
    assert_eq!(entry["action"], "MoveLeaf");
    assert_eq!(entry["actor"]["user"], id("user.paula"));
    assert_eq!(entry["target"]["id"], id("leaf.team"));
    assert_eq!(entry["target"]["label"], "Team");
    assert_eq!(entry["site"], Value::Null);
    assert_eq!(entry["site_group"], "demo");
    let details = &entry["details"];
    assert_eq!(details["redirects_created"], 1, "{details:#}");
    let mut keys: Vec<&str> = details
        .as_object()
        .expect("details")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "changes",
            "from_parent",
            "position",
            "redirects_created",
            "to_parent"
        ]
    );
    assert_eq!(details["from_parent"], id("leaf.about"));
    assert_eq!(details["to_parent"], id("leaf.home"));
    assert_eq!(details["position"], "last");
    assert_eq!(details["changes"], output["changes"]);
    let events = events_named(&app, "LeafMoved");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["leaf"], id("leaf.team"));
    assert_eq!(events[0]["from_parent"], id("leaf.about"));
    assert_eq!(events[0]["to_parent"], id("leaf.home"));
    assert_eq!(events[0]["redirects_created"], 1);
    assert_eq!(app.write_log().len(), 1);
}

/// The three public changes of a move of `leaf.about` under `leaf.services`.
fn about_under_services() -> Value {
    let about = id("leaf.about");
    let team = id("leaf.team");
    json!([
        { "site": "demo-en", "leaf": about, "from": "/about", "to": "/services/about" },
        { "site": "demo-en", "leaf": team, "from": "/about/team", "to": "/services/about/team" },
        { "site": "demo-nl", "leaf": about, "from": "/over-ons", "to": "/diensten/over-ons" },
    ])
}

#[laravel::test]
async fn ac_struct_02_a_moved_subtree_lists_its_public_changes_by_site_then_depth_first() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = move_as(
        &app,
        "paula",
        "leaf.about",
        Some("leaf.services"),
        json!({}),
    )
    .await
    .expect("paula moves about");

    assert_eq!(output["redirects_created"], 3, "{output:#}");
    assert_eq!(output["changes"], about_under_services());
    assert_eq!(
        get(&app, "leaf.about", "demo-nl").await["status"],
        "changed"
    );
}

#[laravel::test]
async fn ac_struct_15_move_preview_shows_the_changes_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = json!({ "leaf": id("leaf.about"), "parent": id("leaf.services") });

    let paula = app
        .as_user("paula")
        .read_json("move_preview", input.clone())
        .await
        .expect("paula previews the move");
    let eddie = app
        .as_user("eddie")
        .read_json("move_preview", input)
        .await
        .expect_err("eddie holds no move");

    assert_eq!(paula["changes"], about_under_services(), "{paula:#}");
    assert_eq!(eddie.kind, ErrorKind::PermissionDenied, "{eddie}");
    assert!(app.write_log().is_empty());
    assert_eq!(get(&app, "leaf.about", "demo-en").await["path"], "/about");
}

#[laravel::test]
async fn move_preview_answers_with_the_error_and_the_redirects_of_the_move() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let preview = async |leaf: &str, parent: &str| {
        app.as_user("paula")
            .read_json(
                "move_preview",
                json!({ "leaf": id(leaf), "parent": id(parent) }),
            )
            .await
    };

    let about = preview("leaf.about", "leaf.services")
        .await
        .expect("a move paula may do");
    let contact = preview("leaf.contact", "leaf.services")
        .await
        .expect("a move without public paths");
    let own = preview("leaf.about", "leaf.team")
        .await
        .expect_err("a leaf never moves into its own subtree");
    let unknown = app
        .as_user("paula")
        .read_json(
            "move_preview",
            json!({ "leaf": oxleaf::id::LeafId::new(), "parent": id("leaf.home") }),
        )
        .await
        .expect_err("an unknown leaf");

    assert_eq!(about["redirects"], 3, "{about:#}");
    assert_eq!(contact, json!({ "changes": [], "redirects": 0 }));
    assert_eq!(reason(&own, ErrorKind::NotAllowedHere), "own_subtree");
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
    assert_eq!(app.database().count("oxleaf_redirects").await, 2);
    assert!(events_named(&app, "LeafMoved").is_empty());
    assert!(app.write_log().is_empty());
    let moved = move_as(
        &app,
        "paula",
        "leaf.about",
        Some("leaf.services"),
        json!({}),
    )
    .await
    .expect("the move itself");
    assert_eq!(moved["changes"], about["changes"]);
    assert_eq!(moved["redirects_created"], about["redirects"]);
}

#[laravel::test]
async fn a_move_or_reorder_to_the_current_place_changes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let audit = audit_count(&app).await;
    let order = home_children(&app, "demo-en").await;

    // contact is the third child of home: after services, before spring.
    let reordered = reorder_as(
        &app,
        "paula",
        "leaf.contact",
        json!({ "before": id("leaf.spring") }),
    )
    .await
    .expect("a reorder to the current place");
    let moved = move_as(
        &app,
        "paula",
        "leaf.contact",
        Some("leaf.home"),
        json!({ "position": { "after": id("leaf.services") } }),
    )
    .await
    .expect("a move to the current place");

    assert_eq!(
        reordered,
        json!({ "leaf": id("leaf.contact"), "parent": id("leaf.home"), "index": 2 })
    );
    assert_eq!(
        moved,
        json!({
            "leaf": id("leaf.contact"), "parent": id("leaf.home"), "changes": [],
            "redirects_created": 0,
        })
    );
    assert_eq!(audit_count(&app).await, audit);
    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());
    assert_eq!(home_children(&app, "demo-en").await, order);
}

#[laravel::test]
async fn a_move_checks_existence_permission_and_the_trash_in_that_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let audit = audit_count(&app).await;
    let unknown = "00000000-0000-4000-8000-00000000abcd";

    let no_leaf = app
        .as_user("paula")
        .dispatch_json("leaf_move", json!({ "leaf": unknown }))
        .await
        .expect_err("no such leaf");
    let no_parent = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_move",
            json!({ "leaf": id("leaf.team"), "parent": unknown }),
        )
        .await
        .expect_err("no such parent, before the permission");
    let trashed_leaf = move_as(&app, "paula", "leaf.oldPromo", Some("leaf.news"), json!({}))
        .await
        .expect_err("oldPromo is in the trash");
    let trashed_parent = move_as(
        &app,
        "paula",
        "leaf.contact",
        Some("leaf.oldPromo"),
        json!({}),
    )
    .await
    .expect_err("oldPromo is in the trash");
    let trashed_reorder = reorder_as(&app, "paula", "leaf.oldPromo", json!("first"))
        .await
        .expect_err("oldPromo is in the trash");
    let missing_position = app
        .as_user("paula")
        .dispatch_json("leaf_reorder", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect_err("a reorder needs a position");

    assert_eq!(no_leaf.kind, ErrorKind::NotFound, "{no_leaf}");
    assert_eq!(no_parent.kind, ErrorKind::NotFound, "{no_parent}");
    assert_eq!(no_parent.to_json()["error"]["resource"], "leaf");
    assert_eq!(trashed_leaf.kind, ErrorKind::Trashed, "{trashed_leaf}");
    assert_eq!(
        reason(&trashed_parent, ErrorKind::Conflict),
        "parent_trashed"
    );
    let details = &trashed_parent.to_json()["error"]["details"];
    assert_eq!(details["parent"], id("leaf.oldPromo"), "{details}");
    assert!(details["label"].is_string(), "{details}");
    assert_eq!(
        trashed_reorder.kind,
        ErrorKind::Trashed,
        "{trashed_reorder}"
    );
    assert_eq!(
        missing_position.kind,
        ErrorKind::InvalidInput,
        "{missing_position}"
    );
    assert_eq!(audit_count(&app).await, audit);
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn the_move_actions_are_registered_with_their_commands_and_listed_for_no_token() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    for (wire, name, code, event, properties, required) in [
        (
            "leaf_move",
            "MoveLeaf",
            "moved",
            "LeafMoved",
            &["leaf", "parent", "position"][..],
            &["leaf"][..],
        ),
        (
            "leaf_reorder",
            "ReorderLeaf",
            "reordered",
            "LeafReordered",
            &["leaf", "position"][..],
            &["leaf", "position"][..],
        ),
    ] {
        let entry = actions.get(wire).unwrap_or_else(|| panic!("{wire}"));
        let meta = &entry.meta;
        assert_eq!(
            (meta.name, meta.audit_code, meta.event),
            (name, code, event)
        );
        assert_eq!(
            meta.needs,
            [oxleaf::action::Permission::Leaf(
                oxleaf::auth::LeafAction::Move
            )],
            "{wire}"
        );
        assert!(!meta.user_only, "{wire}");
        assert_eq!(
            [meta.cli, meta.mcp, meta.destructive],
            [true, true, false],
            "{wire}"
        );
        let schema = &entry.input_schema;
        let keys: Vec<&str> = schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, properties, "{wire}");
        let mut listed: Vec<&str> = schema["required"]
            .as_array()
            .expect("required")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        listed.sort_unstable();
        assert_eq!(listed, required, "{wire}");
    }
    let schema = &actions.get("leaf_move").expect("registered").input_schema;
    assert_eq!(schema["properties"]["position"]["default"], "last");
    assert!(
        schema["properties"]["parent"].to_string().contains("null"),
        "parent takes null: {schema:#}"
    );
    let commands = app.command_names();
    for command in ["oxleaf:leaf:move", "oxleaf:leaf:reorder"] {
        assert!(commands.iter().any(|name| name == command), "{command}");
    }
    let listed = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .call("tools/list", json!({}))
        .await;
    let names = crate::mcp::names(&listed);
    for tool in ["leaf_move", "leaf_reorder"] {
        assert!(!names.contains(&tool.to_owned()), "{tool}: {names:?}");
    }
}

#[laravel::test]
async fn a_move_through_the_command_line_moves_once() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .command(&[
            "oxleaf:leaf:move",
            "--as",
            "paula@oxleaf.test",
            "--leaf",
            &id("leaf.team"),
            "--parent",
            &id("leaf.home"),
        ])
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(get(&app, "leaf.team", "demo-en").await["path"], "/team");
    assert_eq!(events_named(&app, "LeafMoved").len(), 1);
}

/// `user` dispatches `EnableLeaf` or `DisableLeaf` (`wire`) on a leaf of the UX fixture on a site,
/// with more input members.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn switch(
    app: &TestApp,
    user: &str,
    wire: &str,
    leaf: &str,
    site: &str,
    more: Value,
) -> Result<Value, Error> {
    let mut input = json!({ "leaf": id(leaf), "site": site });
    input
        .as_object_mut()
        .expect("an object")
        .extend(more.as_object().expect("an object").clone());
    app.as_user(user).dispatch_json(wire, input).await
}

#[laravel::test]
async fn ac_struct_16_disable_and_enable_keep_the_version_and_the_revisions() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let version = get(&app, "leaf.services", "demo-nl").await["version"].clone();
    assert_eq!(revision_count(&app, "leaf.services", "demo-nl").await, 2);

    switch(
        &app,
        "paula",
        "leaf_disable",
        "leaf.services",
        "demo-nl",
        json!({}),
    )
    .await
    .expect("paula disables services on demo-nl");
    let off = get(&app, "leaf.services", "demo-nl").await;
    let revisions_off = revision_count(&app, "leaf.services", "demo-nl").await;
    switch(
        &app,
        "paula",
        "leaf_enable",
        "leaf.services",
        "demo-nl",
        json!({}),
    )
    .await
    .expect("paula enables services on demo-nl");
    let on = get(&app, "leaf.services", "demo-nl").await;

    assert_eq!(off["status"], "disabled", "{off:#}");
    assert_eq!(off["version"], version, "{off:#}");
    assert_eq!(revisions_off, 2);
    assert_eq!(on["status"], "published", "{on:#}");
    assert_eq!(revision_count(&app, "leaf.services", "demo-nl").await, 2);
    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    let items = page["items"].as_array().expect("items");
    let newest: Vec<(&Value, &Value)> = items[..2]
        .iter()
        .map(|entry| (&entry["code"], &entry["site"]))
        .collect();
    assert_eq!(
        newest,
        [
            (&json!("enabled_on_site"), &json!("demo-nl")),
            (&json!("disabled_on_site"), &json!("demo-nl")),
        ]
    );
}

#[laravel::test]
async fn ac_struct_17_an_editor_and_a_translator_may_not_switch_a_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let eddie = switch(
        &app,
        "eddie",
        "leaf_disable",
        "leaf.services",
        "demo-nl",
        json!({}),
    )
    .await
    .expect_err("eddie holds no publish");
    let tess = switch(
        &app,
        "tess",
        "leaf_enable",
        "leaf.team",
        "demo-nl",
        json!({ "start_from": "empty" }),
    )
    .await
    .expect_err("tess holds no publish");

    assert_eq!(eddie.kind, ErrorKind::PermissionDenied, "{eddie}");
    assert_eq!(tess.kind, ErrorKind::PermissionDenied, "{tess}");
}

#[laravel::test]
async fn ac_struct_18_a_scheduled_leaf_is_scheduled_again_after_a_re_enable() {
    let app = TestApp::fixture(Fixture::Ux).await;

    switch(
        &app,
        "paula",
        "leaf_disable",
        "leaf.spring",
        "demo-en",
        json!({}),
    )
    .await
    .expect("paula disables spring");
    switch(
        &app,
        "paula",
        "leaf_enable",
        "leaf.spring",
        "demo-en",
        json!({}),
    )
    .await
    .expect("paula enables spring");

    let spring = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(spring["status"], "scheduled", "{spring:#}");
    assert_eq!(
        spring["schedule"]["publish_at"], "2026-12-08T09:00:00Z",
        "{spring:#}"
    );
}

#[laravel::test]
async fn ac_struct_12_no_move_into_or_of_a_leaf_in_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");

    let into = move_as(
        &app,
        "paula",
        "leaf.contact",
        Some("leaf.spring"),
        json!({}),
    )
    .await
    .expect_err("the parent is in the trash");
    let of = move_as(&app, "paula", "leaf.spring", Some("leaf.about"), json!({}))
        .await
        .expect_err("the leaf is in the trash");

    assert_eq!(reason(&into, ErrorKind::Conflict), "parent_trashed");
    assert_eq!(of.kind, ErrorKind::Trashed, "{of}");
}

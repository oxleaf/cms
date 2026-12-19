//! LTREE: the tree of a site group: its roots, slugs, paths and URLs, and how `leaf_get` and
//! `tree_list` show it.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others check what the
//! ACs stand on: `tree_list` with a tree panel and with its search, and `leaf_usages`. Every test
//! runs on both databases.

use oxleaf::action::ErrorData;
use oxleaf::auth::{AssignmentInput, PanelLimit, Scope, UpdateUser};
use oxleaf::site::SiteRegistry;
use oxleaf::site::tree::{apply_slug, check_slug, slugify};
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::schemas::{owned, tree};

/// The UUID string of a symbolic name of the UX fixture.
fn id(name: &str) -> String {
    fixture_id(name).to_string()
}

/// `leaf_get` for a leaf of the UX fixture on a site, as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn leaf_get(app: &TestApp, user: &str, leaf: &str, site: &str) -> Result<Value, Error> {
    app.as_user(user)
        .read_json("leaf_get", json!({ "leaf": id(leaf), "site": site }))
        .await
}

/// `tree_list` as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn tree_list(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).read_json("tree_list", input).await
}

/// The `leaf` members of the items of a page, as the symbolic names of `names`.
fn leaves<'a>(page: &Value, names: &[&'a str]) -> Vec<&'a str> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            let leaf = item["leaf"].as_str().expect("a leaf id");
            names
                .iter()
                .copied()
                .find(|name| id(name) == leaf)
                .unwrap_or_else(|| panic!("{leaf} is none of {names:?}"))
        })
        .collect()
}

/// The localizations entry of a `leaf_get` result for a site.
fn localization<'a>(detail: &'a Value, site: &str) -> &'a Value {
    detail["localizations"]
        .as_array()
        .expect("localizations")
        .iter()
        .find(|entry| entry["site"] == site)
        .unwrap_or_else(|| panic!("no entry for {site}: {detail:#}"))
}

/// The origin of a site of the app.
fn origin(app: &TestApp, site: &str) -> String {
    app.resolve::<SiteRegistry>()
        .site(site)
        .expect("a site of the app")
        .origin()
        .to_owned()
}

/// The children of `leaf.home` in sibling order.
const HOME_CHILDREN: [&str; 7] = [
    "leaf.about",
    "leaf.services",
    "leaf.contact",
    "leaf.spring",
    "leaf.longPage",
    "leaf.news",
    "leaf.categories",
];

#[laravel::test]
async fn ac_ltree_01_a_leaf_has_one_id_and_type_and_a_slug_and_path_per_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let en = leaf_get(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada may view it");
    let nl = leaf_get(&app, "ada", "leaf.about", "demo-nl")
        .await
        .expect("ada may view it");

    for detail in [&en, &nl] {
        assert_eq!(detail["leaf"], id("leaf.about"), "{detail:#}");
        assert_eq!(detail["content_type"], "page");
    }
    assert_eq!(
        (&en["slug"], &en["path"]),
        (&json!("about"), &json!("/about"))
    );
    assert_eq!(
        (&nl["slug"], &nl["path"]),
        (&json!("over-ons"), &json!("/over-ons"))
    );
}

#[laravel::test]
async fn ac_ltree_02_a_localization_has_its_path_and_the_url_of_its_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let detail = leaf_get(&app, "ada", "leaf.helloOxleaf", "demo-en")
        .await
        .expect("ada may view it");

    let en = localization(&detail, "demo-en");
    assert_eq!(en["path"], "/news/hello-oxleaf");
    assert_eq!(
        en["url"],
        format!("{}/news/hello-oxleaf", origin(&app, "demo-en"))
    );
    let nl = localization(&detail, "demo-nl");
    assert_eq!(nl["path"], "/nieuws/hallo-oxleaf");
    assert_eq!(
        nl["url"],
        format!("{}/nl/nieuws/hallo-oxleaf", origin(&app, "demo-nl"))
    );
}

#[laravel::test]
async fn ac_ltree_03_the_home_leaf_has_no_slug_and_the_root_path_on_every_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let detail = leaf_get(&app, "ada", "leaf.home", "demo-en")
        .await
        .expect("ada may view it");

    assert_eq!(detail["slug"], "");
    assert_eq!(detail["path"], "/");
    assert_eq!(
        localization(&detail, "demo-en")["url"],
        format!("{}/", origin(&app, "demo-en"))
    );
    let nl = localization(&detail, "demo-nl");
    assert_eq!(nl["path"], "/");
    assert_eq!(nl["url"], format!("{}/nl/", origin(&app, "demo-nl")));
}

#[laravel::test]
async fn ac_ltree_04_a_leaf_under_data_has_a_path_and_no_url() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let detail = leaf_get(&app, "ada", "leaf.settings", "demo-nl")
        .await
        .expect("ada may view it");

    assert_eq!(detail["path"], "/_data/settings");
    let entries = detail["localizations"].as_array().expect("localizations");
    assert_eq!(entries.len(), 2, "{detail:#}");
    for entry in entries {
        assert_eq!(entry["url"], Value::Null, "{entry}");
    }
}

#[laravel::test]
async fn ac_ltree_05_the_two_roots_list_the_home_leaf_and_the_data_leaves() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let routable = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "root": "routable" }),
    )
    .await
    .expect("ada may list the tree");
    let data = tree_list(&app, "ada", json!({ "site": "demo-en", "root": "data" }))
        .await
        .expect("ada may list the tree");

    assert_eq!(leaves(&routable, &["leaf.home"]), ["leaf.home"]);
    assert_eq!(
        leaves(&data, &["leaf.mainMenu", "leaf.settings"]),
        ["leaf.mainMenu", "leaf.settings"]
    );
    for page in [&routable, &data] {
        for item in page["items"].as_array().expect("items") {
            assert_ne!(item["path"], "/_data", "{item}");
        }
    }
}

#[laravel::test]
async fn ac_ltree_13_a_routable_child_type_of_a_non_routable_type_stops_the_boot() {
    let failure = tree::changed("folder", "post")
        .await
        .try_build()
        .await
        .err()
        .unwrap_or_else(|| panic!("folder with post boots"));
    let error = failure
        .site_errors
        .iter()
        .find(|error| error.code == "tree.mixed_routability")
        .unwrap_or_else(|| panic!("no tree.mixed_routability: {:#?}", failure.site_errors));
    assert!(
        error.message.contains("folder") && error.message.contains("post"),
        "{}",
        error.message
    );

    // A routable type may allow a non-routable child: an owned child leaf.
    tree::changed("page", "item")
        .await
        .try_build()
        .await
        .unwrap_or_else(|failure| panic!("page with item does not boot: {}", failure.message));
}

/// The vectors of `slugify`: input and result.
fn slug_vectors() -> Vec<(String, String)> {
    let a = |n: usize| "a".repeat(n);
    vec![
        ("My first post".into(), "my-first-post".into()),
        ("Categorieën".into(), "categorieen".into()),
        ("Release notes 0.1".into(), "release-notes-0-1".into()),
        ("  Hello,   World!  ".into(), "hello-world".into()),
        ("Straße & Ærø".into(), "strasse-aero".into()),
        ("Über uns".into(), "uber-uns".into()),
        ("don't".into(), "don-t".into()),
        ("Łódź".into(), "lodz".into()),
        ("ĲSVRĲ".into(), "ijsvrij".into()),
        ("İstanbul".into(), "istanbul".into()),
        ("over-ons".into(), "over-ons".into()),
        ("日本語".into(), String::new()),
        ("---".into(), String::new()),
        (a(101), a(100)),
        (format!("{} b", a(99)), a(99)),
    ]
}

#[laravel::test]
async fn ac_ltree_14_slugify_gives_the_vectors_and_is_idempotent() {
    for (input, expected) in slug_vectors() {
        let slug = slugify(&input);
        assert_eq!(slug, expected, "{input:?}");
        assert_eq!(slugify(&slug), slug, "{input:?}");
    }
}

#[laravel::test]
async fn ac_ltree_36_a_leaf_without_a_localization_is_listed_disabled_without_a_path() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-nl", "parent": id("leaf.home") }),
    )
    .await
    .expect("ada may list the children");

    assert_eq!(leaves(&page, &HOME_CHILDREN), HOME_CHILDREN);
    let long_page = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["leaf"] == id("leaf.longPage"))
        .expect("leaf.longPage");
    assert_eq!(long_page["status"], "disabled");
    assert_eq!(long_page["path"], Value::Null);
}

#[laravel::test]
async fn ac_ltree_46_a_leaf_is_not_found_on_a_site_of_another_group() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let routable = tree_list(
        &app,
        "ada",
        json!({ "site": "brand-b-en", "root": "routable" }),
    )
    .await
    .expect("ada may list the tree");
    let about = leaf_get(&app, "ada", "leaf.about", "brand-b-en").await;

    assert_eq!(leaves(&routable, &["leaf.bHome"]), ["leaf.bHome"]);
    let error = about.expect_err("not in the group of brand-b-en");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn a_tree_panel_lists_its_root_and_marks_the_branches_of_a_list_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let top = tree_list(&app, "ada", json!({ "site": "demo-en", "panel": "pages" }))
        .await
        .expect("ada may list the panel");
    assert_eq!(leaves(&top, &["leaf.home"]), ["leaf.home"]);
    assert_eq!(top["total"], 1);
    assert!(top["items"][0].get("children_panel").is_none(), "{top:#}");

    let level = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "pages", "parent": id("leaf.home") }),
    )
    .await
    .expect("ada may list the panel");
    assert_eq!(leaves(&level, &HOME_CHILDREN), HOME_CHILDREN);
    let children_panel = |name: &str| {
        level["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|item| item["leaf"] == id(name))
            .expect("an item")
            .get("children_panel")
            .cloned()
    };
    assert_eq!(children_panel("leaf.news"), Some(json!("news")));
    assert_eq!(children_panel("leaf.categories"), Some(json!("categories")));
    assert_eq!(children_panel("leaf.about"), None);
    assert!(
        level["items"][0].get("matched").is_none(),
        "matched is for a search only"
    );

    // The children of an excluded branch belong to its list panel, not to the tree panel.
    let excluded = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "pages", "parent": id("leaf.news") }),
    )
    .await
    .expect("ada may list the panel");
    assert_eq!(excluded["total"], 0);
    assert_eq!(excluded["items"], json!([]));

    // Only a tree panel of the site's group; an unknown handle is not found.
    let list = tree_list(&app, "ada", json!({ "site": "demo-en", "panel": "news" }))
        .await
        .expect_err("a list panel");
    assert_eq!(list.kind, ErrorKind::InvalidInput, "{list}");
    let unknown = tree_list(&app, "ada", json!({ "site": "demo-en", "panel": "nope" }))
        .await
        .expect_err("no such panel");
    assert!(
        matches!(&unknown.data, ErrorData::NotFound { resource, .. } if resource == "panel"),
        "{unknown:?}"
    );
}

#[laravel::test]
async fn the_search_of_a_tree_panel_lists_the_matches_with_their_ancestors() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let names = ["leaf.home", "leaf.about", "leaf.team"];

    let found = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "pages", "q": "team" }),
    )
    .await
    .expect("ada may search the panel");

    assert_eq!(found["total"], 1, "{found:#}");
    assert_eq!(leaves(&found, &names), names);
    let matched: Vec<&Value> = found["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| &item["matched"])
        .collect();
    assert_eq!(matched, [&json!(false), &json!(false), &json!(true)]);

    // A leaf below an excluded branch is not in the panel.
    let excluded = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "pages", "q": "hello" }),
    )
    .await
    .expect("ada may search the panel");
    assert_eq!(excluded["total"], 0, "{excluded:#}");

    // A search needs a panel, and lists the whole panel.
    for (input, pointer) in [
        (json!({ "site": "demo-en", "q": "team" }), "/panel"),
        (
            json!({ "site": "demo-en", "panel": "pages", "q": "team", "parent": id("leaf.home") }),
            "/parent",
        ),
        (
            json!({ "site": "demo-en", "parent": id("leaf.home"), "root": "data" }),
            "/root",
        ),
    ] {
        let error = tree_list(&app, "ada", input).await.expect_err("refused");
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
        let ErrorData::InvalidInput { issues } = &error.data else {
            panic!("{error:?}");
        };
        assert_eq!(issues[0].pointer, pointer);
    }
}

#[laravel::test]
async fn tree_list_pages_its_rows_and_refuses_a_page_size_above_200() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let second = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "parent": id("leaf.home"), "page": 2, "per_page": 3 }),
    )
    .await
    .expect("ada may list the children");
    assert_eq!(second["total"], 7);
    assert_eq!(
        (&second["page"], &second["per_page"]),
        (&json!(2), &json!(3))
    );
    assert_eq!(
        leaves(&second, &HOME_CHILDREN),
        ["leaf.spring", "leaf.longPage", "leaf.news"]
    );
    let past = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "parent": id("leaf.home"), "page": 9 }),
    )
    .await
    .expect("a page past the end");
    assert_eq!((&past["items"], &past["total"]), (&json!([]), &json!(7)));

    let error = tree_list(&app, "ada", json!({ "site": "demo-en", "per_page": 201 }))
        .await
        .expect_err("too many per page");
    let ErrorData::InvalidInput { issues } = &error.data else {
        panic!("{error:?}");
    };
    assert_eq!(
        (issues[0].pointer.as_str(), issues[0].code.as_str()),
        ("/per_page", "range")
    );
}

#[laravel::test]
async fn a_panel_limited_reader_sees_only_the_rows_of_its_panels() {
    let app = TestApp::fixture(Fixture::Ux).await;

    // `nora` holds the News panel only: the children of Home are out of her panels, the News
    // articles are hers.
    let home = tree_list(
        &app,
        "nora",
        json!({ "site": "demo-en", "parent": id("leaf.home") }),
    )
    .await
    .expect_err("Home is outside the News panel");
    assert_eq!(home.kind, ErrorKind::PermissionDenied, "{home}");
    let top = tree_list(&app, "nora", json!({ "site": "demo-en" }))
        .await
        .expect("nora may list the top, which she cannot see");
    assert_eq!((&top["items"], &top["total"]), (&json!([]), &json!(0)));
    let detail = leaf_get(&app, "nora", "leaf.helloOxleaf", "demo-en")
        .await
        .expect("an article of the News panel");
    assert_eq!(detail["has_children"], false);
    assert_eq!(detail["can"], json!(["view", "edit"]));
}

#[laravel::test]
async fn leaf_usages_counts_every_usage_and_lists_the_viewable_ones() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let sources = ["leaf.mainMenu", "leaf.about"];

    let usages = app
        .as_user("ada")
        .read_json("leaf_usages", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect("ada may view the leaf");

    // Sources under `/_data` first, the sites of one source together in group order.
    assert_eq!(usages["total"], 4, "{usages:#}");
    let rows: Vec<(&str, &str)> = usages["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            let leaf = item["leaf"].as_str().expect("a leaf");
            let name = sources
                .into_iter()
                .find(|name| id(name) == leaf)
                .expect("a known source");
            (name, item["site"].as_str().expect("a site"))
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("leaf.mainMenu", "demo-en"),
            ("leaf.mainMenu", "demo-nl"),
            ("leaf.about", "demo-en"),
            ("leaf.about", "demo-nl"),
        ]
    );
    let about = &usages["items"][2];
    assert_eq!(about["paths"][0]["target"]["kind"], "leaf");
    assert_eq!(about["paths"][0]["target"]["id"], id("leaf.contact"));
    assert_eq!(about["paths"][0]["in_draft"], true);
    // Each path carries its schema path: the block type in place of a block's `_uid`, nothing
    // for a list item's, so the admin labels it without reading the document.
    assert_eq!(
        about["paths"][0]["schema_path"], "blocks.cta.link",
        "{about:#}"
    );
    let menu = &usages["items"][0];
    assert_eq!(menu["paths"][0]["schema_path"], "items.link", "{menu:#}");
    assert_ne!(menu["paths"][0]["field_path"], "items.link", "{menu:#}");

    // References from inside the subtree do not count.
    let home = app
        .as_user("ada")
        .read_json("leaf_usages", json!({ "leaf": id("leaf.home") }))
        .await
        .expect("ada may view the leaf");
    assert_eq!(home["total"], 2, "{home:#}");

    // A reader limited to the Pages panel sees the usage in About us, not in the main menu.
    app.as_user("ada")
        .dispatch(UpdateUser {
            user: oxleaf::id::UserId::from_uuid(fixture_id("user.nora")).expect("never nil"),
            base_version: user_version(&app, "user.nora").await,
            name: None,
            admin_language: None,
            assignments: Some(vec![AssignmentInput {
                role: "viewer".to_owned(),
                scope: Scope::SiteGroup("demo".to_owned()),
                panels: PanelLimit::Only(vec!["pages".to_owned()]),
            }]),
        })
        .await
        .expect("ada changes nora's assignments");
    let limited = app
        .as_user("nora")
        .read_json("leaf_usages", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect("nora may view Contact");
    assert_eq!(limited["total"], 4, "{limited:#}");
    let leaves: Vec<&Value> = limited["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| &item["leaf"])
        .collect();
    assert_eq!(leaves, [&json!(id("leaf.about")), &json!(id("leaf.about"))]);

    // A leaf the reader may view on no site, and an unknown leaf.
    let denied = app
        .as_user("bob")
        .read_json("leaf_usages", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect_err("bob holds nothing on demo");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    let unknown = app
        .as_user("ada")
        .read_json(
            "leaf_usages",
            json!({ "leaf": "00000000-0000-4000-8000-00000000abcd" }),
        )
        .await
        .expect_err("no such leaf");
    assert!(
        matches!(&unknown.data, ErrorData::NotFound { resource, .. } if resource == "leaf"),
        "{unknown:?}"
    );
}

/// The current version of a user of the UX fixture, through `user_get` as `ada`.
async fn user_version(app: &TestApp, name: &str) -> oxleaf::storage::Version {
    let user = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": id(name) }))
        .await
        .expect("ada may read users");
    serde_json::from_value(user["version"].clone()).expect("a version")
}

#[laravel::test]
async fn the_schema_tree_boots_with_its_sites_roles_and_users() {
    let app = tree::build().await;
    let sites = app.resolve::<SiteRegistry>();

    let handles: Vec<(&str, &str, &str)> = sites
        .sites()
        .map(|site| (site.handle(), site.origin(), site.prefix()))
        .collect();
    assert_eq!(
        handles,
        [
            ("main-en", "http://tree.test", ""),
            ("main-de", "http://tree.test", "/de"),
            ("other-en", "http://other.test", ""),
        ]
    );
    assert_eq!(sites.admin_origin(), "http://tree.test");
    for (user, site) in [
        ("root", "main-en"),
        ("root", "other-en"),
        ("pia", "main-de"),
    ] {
        let empty = tree_list(&app, user, json!({ "site": site }))
            .await
            .unwrap_or_else(|error| panic!("{user} on {site}: {error}"));
        assert_eq!(empty["total"], 0, "{user} on {site}");
    }
    let tom = tree_list(&app, "tom", json!({ "site": "main-en" }))
        .await
        .expect_err("tom holds nothing on main-en");
    assert_eq!(tom.kind, ErrorKind::PermissionDenied, "{tom}");
}

/// `CreateLeaf` as a user, its input as JSON.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn create(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).dispatch_json("leaf_create", input).await
}

/// `CreateLeaf` as a user that must succeed; its output.
async fn created(app: &TestApp, user: &str, input: Value) -> Value {
    create(app, user, input.clone())
        .await
        .unwrap_or_else(|error| panic!("{user} creates {input}: {error}"))
}

/// The problems of a `ValidationFailed` error as `(path, key, args, tier)` in JSON.
fn problems(error: &Error) -> Vec<Value> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    error.to_json()["error"]["problems"]
        .as_array()
        .expect("problems")
        .clone()
}

/// The one problem of a `ValidationFailed` error about the slug: its key and arguments; its path
/// is `@slug` and its tier `save`.
fn slug_problem(error: &Error) -> (String, Value) {
    let problems = problems(error);
    assert_eq!(problems.len(), 1, "{problems:#?}");
    let problem = &problems[0];
    assert_eq!(problem["path"], "@slug", "{problem}");
    assert_eq!(problem["tier"], "save", "{problem}");
    (
        problem["key"].as_str().expect("a key").to_owned(),
        problem["args"].clone(),
    )
}

/// The reason of a `NotAllowedHere` or `Conflict` error.
fn reason(error: &Error, kind: ErrorKind) -> String {
    assert_eq!(error.kind, kind, "{error}");
    match &error.data {
        ErrorData::NotAllowedHere { reason, .. } | ErrorData::Conflict { reason, .. } => {
            reason.clone()
        }
        other => panic!("no reason: {other:?}"),
    }
}

/// The children of a parent on a site as `ada` sees them, with up to 200 per page.
async fn children(app: &TestApp, parent: &str, site: &str) -> Value {
    tree_list(
        app,
        "ada",
        json!({ "site": site, "parent": parent, "per_page": 200 }),
    )
    .await
    .unwrap_or_else(|error| panic!("the children of {parent} on {site}: {error}"))
}

/// The total of `audit_list` as `ada`.
async fn audit_count(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log")["total"]
        .as_u64()
        .expect("a total")
}

/// An article under `leaf.news` on `demo-en`, with more input members.
fn article(more: Value) -> Value {
    let mut input =
        json!({ "site": "demo-en", "content_type": "article", "parent": id("leaf.news") });
    input
        .as_object_mut()
        .expect("an object")
        .extend(more.as_object().expect("an object").clone());
    input
}

/// A `page` on a site of `Tree`, under a parent (`None`: the root), with more input members.
fn tree_page(site: &str, parent: Option<&str>, more: Value) -> Value {
    let mut input = json!({ "site": site, "content_type": "page", "parent": parent });
    input
        .as_object_mut()
        .expect("an object")
        .extend(more.as_object().expect("an object").clone());
    input
}

/// The id of the leaf an output names.
fn leaf_of(output: &Value) -> String {
    output["leaf"].as_str().expect("a leaf id").to_owned()
}

#[laravel::test]
async fn ac_ltree_06_a_leaf_without_parent_of_a_non_routable_type_goes_under_data() {
    let app = tree::build().await;

    let main = created(
        &app,
        "root",
        json!({ "site": "main-en", "content_type": "folder", "fields": { "title": "Docs" } }),
    )
    .await;
    let other = created(
        &app,
        "root",
        json!({ "site": "other-en", "content_type": "folder", "fields": { "title": "Docs" } }),
    )
    .await;

    for output in [&main, &other] {
        assert_eq!(output["slug"], "docs", "{output}");
        assert_eq!(output["path"], "/_data/docs", "{output}");
    }
    assert_ne!(main["leaf"], other["leaf"]);
}

#[laravel::test]
async fn ac_ltree_07_a_routable_leaf_without_parent_is_the_home_leaf() {
    let app = tree::build().await;

    let home = created(
        &app,
        "root",
        tree_page("main-en", None, json!({ "fields": { "title": "Welcome" } })),
    )
    .await;

    assert_eq!(home["slug"], "");
    assert_eq!(home["path"], "/");
    let top = tree_list(
        &app,
        "root",
        json!({ "site": "main-en", "root": "routable" }),
    )
    .await
    .expect("root lists the tree");
    let items = top["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{top:#}");
    assert_eq!(items[0]["leaf"], home["leaf"]);
}

#[laravel::test]
async fn ac_ltree_08_the_home_leaf_takes_no_slug() {
    let app = tree::build().await;

    let error = create(
        &app,
        "root",
        tree_page("main-en", None, json!({ "slug": "home" })),
    )
    .await
    .expect_err("a slug for the home leaf");

    assert_eq!(slug_problem(&error).0, "validation.slug.home");
    let top = tree_list(
        &app,
        "root",
        json!({ "site": "main-en", "root": "routable" }),
    )
    .await
    .expect("root lists the tree");
    assert_eq!(top["items"], json!([]), "{top:#}");
}

#[laravel::test]
async fn ac_ltree_09_a_second_home_leaf_is_not_allowed() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = create(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_type": "page", "fields": { "title": "Second home" } }),
    )
    .await
    .expect_err("the tree has a home leaf");

    assert_eq!(reason(&error, ErrorKind::NotAllowedHere), "home_exists");
}

#[laravel::test]
async fn ac_ltree_10_a_page_never_goes_under_a_leaf_without_a_url() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let news = children(&app, &id("leaf.news"), "demo-en").await["total"].clone();
    let settings = children(&app, &id("leaf.settings"), "demo-nl").await["total"].clone();
    let audit = audit_count(&app).await;

    let under_news = create(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_type": "settings", "parent": id("leaf.news") }),
    )
    .await
    .expect_err("an article list allows no settings");
    let under_settings = create(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_type": "page", "parent": id("leaf.settings") }),
    )
    .await
    .expect_err("settings is not routable");

    assert_eq!(
        reason(&under_news, ErrorKind::NotAllowedHere),
        "child_type_not_allowed"
    );
    assert_eq!(
        reason(&under_settings, ErrorKind::NotAllowedHere),
        "mixed_routability"
    );
    assert_eq!(
        children(&app, &id("leaf.news"), "demo-en").await["total"],
        news
    );
    assert_eq!(
        children(&app, &id("leaf.settings"), "demo-nl").await["total"],
        settings
    );
    assert_eq!(audit_count(&app).await, audit);
}

#[laravel::test]
async fn ac_ltree_11_a_parent_takes_only_its_allowed_child_types() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = create(
        &app,
        "ada",
        json!({
            "site": "demo-en", "content_type": "page", "parent": id("leaf.helloOxleaf"),
            "fields": { "title": "Under an article" },
        }),
    )
    .await
    .expect_err("an article allows no children");

    assert_eq!(
        reason(&error, ErrorKind::NotAllowedHere),
        "child_type_not_allowed"
    );
}

#[laravel::test]
async fn ac_ltree_12_paths_follow_the_parents_and_a_post_takes_no_children() {
    let app = tree::build().await;
    let home = created(
        &app,
        "root",
        tree_page("main-en", None, json!({ "fields": { "title": "Home" } })),
    )
    .await;

    let one = created(
        &app,
        "root",
        tree_page(
            "main-en",
            Some(&leaf_of(&home)),
            json!({ "fields": { "title": "One" } }),
        ),
    )
    .await;
    let two = created(
        &app,
        "root",
        tree_page(
            "main-en",
            Some(&leaf_of(&one)),
            json!({ "fields": { "title": "Two" } }),
        ),
    )
    .await;
    let three = created(
        &app,
        "root",
        json!({
            "site": "main-en", "content_type": "post", "parent": leaf_of(&two),
            "fields": { "title": "Three" },
        }),
    )
    .await;
    let four = create(
        &app,
        "root",
        json!({
            "site": "main-en", "content_type": "post", "parent": leaf_of(&three),
            "fields": { "title": "Four" },
        }),
    )
    .await
    .expect_err("a post allows no children");

    assert_eq!(
        [&one["path"], &two["path"], &three["path"]],
        [&json!("/one"), &json!("/one/two"), &json!("/one/two/three")]
    );
    assert_eq!(
        reason(&four, ErrorKind::NotAllowedHere),
        "child_type_not_allowed"
    );
}

#[laravel::test]
async fn ac_ltree_15_a_given_slug_is_normalized() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = created(
        &app,
        "ada",
        article(json!({ "fields": { "title": "X" }, "slug": "My Post!" })),
    )
    .await;

    assert_eq!(output["slug"], "my-post");
    assert_eq!(output["path"], "/news/my-post");
}

#[laravel::test]
async fn ac_ltree_16_a_slug_that_is_invalid_too_long_or_empty_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let mut keys = Vec::new();
    for slug in ["!!!".to_owned(), "a".repeat(101), String::new()] {
        let error = create(&app, "ada", article(json!({ "slug": slug })))
            .await
            .expect_err("the slug is refused");
        keys.push(slug_problem(&error));
    }

    assert_eq!(
        keys,
        [
            ("validation.slug.invalid".to_owned(), json!({})),
            ("validation.maxLength".to_owned(), json!({ "max": 100 })),
            ("validation.slug.required".to_owned(), json!({})),
        ]
    );
}

#[laravel::test]
async fn ac_ltree_17_a_given_slug_a_sibling_uses_is_taken() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = children(&app, &id("leaf.news"), "demo-en").await;

    let error = create(
        &app,
        "ada",
        article(json!({ "fields": { "title": "Hello Oxleaf" }, "slug": "hello-oxleaf" })),
    )
    .await
    .expect_err("the slug is taken");

    assert_eq!(slug_problem(&error).0, "validation.slug.taken");
    let after = children(&app, &id("leaf.news"), "demo-en").await;
    assert_eq!(after["total"], before["total"]);
    assert_eq!(after["items"], before["items"]);
}

#[laravel::test]
async fn ac_ltree_18_a_slug_is_free_on_another_site_and_under_another_name() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let en = created(&app, "ada", article(json!({ "slug": "product" }))).await;
    let nl = created(
        &app,
        "ada",
        json!({
            "site": "demo-nl", "content_type": "article", "parent": id("leaf.news"),
            "slug": "hello-oxleaf",
        }),
    )
    .await;

    assert_eq!(en["path"], "/news/product");
    assert_eq!(nl["path"], "/nieuws/hello-oxleaf");
}

#[laravel::test]
async fn ac_ltree_21_a_derived_slug_that_is_taken_gets_a_number() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let first = created(
        &app,
        "ada",
        article(json!({ "fields": { "title": "Hello Oxleaf" } })),
    )
    .await;
    let second = created(
        &app,
        "ada",
        article(json!({ "fields": { "title": "Hello Oxleaf" } })),
    )
    .await;

    assert_eq!(first["slug"], "hello-oxleaf-2");
    assert_eq!(second["slug"], "hello-oxleaf-3");
}

#[laravel::test]
async fn ac_ltree_22_a_title_without_a_slug_gives_the_content_type_handle() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let empty = created(&app, "ada", article(json!({ "fields": { "title": "" } }))).await;
    let japanese = created(
        &app,
        "ada",
        article(json!({ "fields": { "title": "日本語" } })),
    )
    .await;

    assert_eq!(empty["slug"], "article");
    assert_eq!(japanese["slug"], "article-2");
}

#[laravel::test]
async fn ac_ltree_23_admin_is_reserved_at_the_top_of_the_admin_host_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let page = |parent: &str, site: &str| json!({ "site": site, "content_type": "page", "parent": id(parent), "slug": "admin" });

    let home = create(&app, "ada", page("leaf.home", "demo-en"))
        .await
        .expect_err("admin is reserved on the admin host");
    let about = created(&app, "ada", page("leaf.about", "demo-en")).await;
    let brand = created(&app, "ada", page("leaf.bHome", "brand-b-en")).await;

    assert_eq!(slug_problem(&home).0, "validation.slug.reserved");
    assert_eq!(about["path"], "/about/admin");
    assert_eq!(brand["path"], "/admin");
}

#[laravel::test]
async fn ac_ltree_24_the_system_segments_are_reserved_on_every_host() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for slug in ["up", "storage", "vendor", "build"] {
        let error = create(
            &app,
            "ada",
            json!({
                "site": "brand-b-en", "content_type": "page", "parent": id("leaf.bHome"),
                "slug": slug,
            }),
        )
        .await
        .expect_err("the segment is reserved");
        assert_eq!(slug_problem(&error).0, "validation.slug.reserved", "{slug}");
    }
}

#[laravel::test]
async fn ac_ltree_25_a_url_path_another_site_captures_is_reserved() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = create(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_type": "page", "parent": id("leaf.home"), "slug": "nl" }),
    )
    .await
    .expect_err("demo-nl captures /nl");

    assert_eq!(slug_problem(&error).0, "validation.slug.reserved");
}

#[laravel::test]
async fn ac_ltree_26_a_derived_slug_that_is_reserved_gets_a_number() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = created(
        &app,
        "ada",
        json!({
            "site": "demo-en", "content_type": "page", "parent": id("leaf.home"),
            "fields": { "title": "Admin" },
        }),
    )
    .await;

    assert_eq!(output["slug"], "admin-2");
    assert_eq!(output["path"], "/admin-2");
}

/// The home leaf of `Tree` on `main-en` and below it a chain of pages with the given slugs, each
/// under the one before; the id of the deepest leaf.
async fn chain(app: &TestApp, slugs: &[String]) -> String {
    let home = created(
        app,
        "root",
        tree_page("main-en", None, json!({ "fields": { "title": "Home" } })),
    )
    .await;
    let mut parent = leaf_of(&home);
    for slug in slugs {
        let page = created(
            app,
            "root",
            tree_page("main-en", Some(&parent), json!({ "slug": slug })),
        )
        .await;
        parent = leaf_of(&page);
    }
    parent
}

#[laravel::test]
async fn ac_ltree_32_a_path_has_at_most_1024_characters() {
    let app = tree::build().await;
    let deepest = chain(&app, &vec!["a".repeat(100); 10]).await;

    let fits = created(
        &app,
        "root",
        tree_page("main-en", Some(&deepest), json!({ "slug": "b".repeat(13) })),
    )
    .await;
    let error = create(
        &app,
        "root",
        tree_page("main-en", Some(&deepest), json!({ "slug": "c".repeat(14) })),
    )
    .await
    .expect_err("the path is too long");

    assert_eq!(fits["path"].as_str().map(str::len), Some(1024), "{fits}");
    assert_eq!(
        slug_problem(&error),
        (
            "validation.slug.pathTooLong".to_owned(),
            json!({ "max": 1024 })
        )
    );
}

#[laravel::test]
async fn ac_ltree_45_of_two_concurrent_creates_of_one_slug_one_succeeds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");
    let input = article(json!({ "slug": "race" }));

    let (first, second) = tokio::join!(
        ada.dispatch_json("leaf_create", input.clone()),
        ada.dispatch_json("leaf_create", input.clone())
    );

    let (succeeded, failed): (Vec<_>, Vec<_>) =
        [first, second].into_iter().partition(Result::is_ok);
    assert_eq!(succeeded.len(), 1, "{succeeded:?} {failed:?}");
    let error = failed
        .into_iter()
        .next()
        .and_then(Result::err)
        .expect("one failed");
    assert_eq!(slug_problem(&error).0, "validation.slug.taken");
    let page = children(&app, &id("leaf.news"), "demo-en").await;
    let racers = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["path"] == "/news/race")
        .count();
    assert_eq!(racers, 1, "{page:#}");
}

#[laravel::test]
async fn ac_ltree_54_a_leaf_is_at_most_32_levels_deep() {
    let app = tree::build().await;
    let slugs: Vec<String> = (1..=31).map(|n| format!("p{n}")).collect();
    let deepest = chain(&app, &slugs).await;

    let error = create(
        &app,
        "root",
        tree_page(
            "main-en",
            Some(&deepest),
            json!({ "fields": { "title": "P32" } }),
        ),
    )
    .await
    .expect_err("too deep");

    assert_eq!(reason(&error, ErrorKind::NotAllowedHere), "too_deep");
    let page = tree_list(
        &app,
        "root",
        json!({ "site": "main-en", "parent": deepest }),
    )
    .await
    .expect("root lists the tree");
    assert_eq!(page["total"], 0, "{page:#}");
}

#[laravel::test]
async fn a_position_places_the_new_leaf_among_its_siblings() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let page = |title: &str, position: Value| {
        json!({
            "site": "demo-en", "content_type": "page", "parent": id("leaf.home"),
            "position": position, "fields": { "title": title },
        })
    };

    let first = created(&app, "ada", page("First", json!("first"))).await;
    let before = created(
        &app,
        "ada",
        page("Before", json!({ "before": id("leaf.services") })),
    )
    .await;
    let after = created(
        &app,
        "ada",
        page("After", json!({ "after": id("leaf.contact") })),
    )
    .await;
    let last = created(&app, "ada", page("Last", json!("last"))).await;

    let order: Vec<String> = children(&app, &id("leaf.home"), "demo-en").await["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["leaf"].as_str().expect("a leaf").to_owned())
        .collect();
    let name = |leaf: &str| -> String {
        for (output, name) in [
            (&first, "first"),
            (&before, "before"),
            (&after, "after"),
            (&last, "last"),
        ] {
            if output["leaf"] == leaf {
                return name.to_owned();
            }
        }
        HOME_CHILDREN
            .iter()
            .find(|child| id(child) == leaf)
            .map(|child| child.trim_start_matches("leaf.").to_owned())
            .expect("a child of home")
    };
    assert_eq!(
        order.iter().map(|leaf| name(leaf)).collect::<Vec<_>>(),
        [
            "first",
            "about",
            "before",
            "services",
            "contact",
            "after",
            "spring",
            "longPage",
            "news",
            "categories",
            "last"
        ]
    );
    for (sibling, position) in [
        ("leaf.team", json!({ "before": id("leaf.team") })),
        ("leaf.oldPromo", json!({ "after": id("leaf.oldPromo") })),
    ] {
        let error = create(&app, "ada", page("Nowhere", position))
            .await
            .expect_err("not a sibling");
        assert_eq!(
            reason(&error, ErrorKind::NotAllowedHere),
            "not_a_sibling",
            "{sibling}"
        );
    }
}

#[laravel::test]
async fn a_parent_that_is_unknown_trashed_foreign_or_not_enabled_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let page = |parent: String, site: &str| json!({ "site": site, "content_type": "page", "parent": parent, "fields": { "title": "X" } });
    let audit = audit_count(&app).await;

    let unknown = create(
        &app,
        "ada",
        page("00000000-0000-4000-8000-00000000abcd".to_owned(), "demo-en"),
    )
    .await
    .expect_err("no such parent");
    let trashed = create(
        &app,
        "ada",
        json!({
            "site": "demo-en", "content_type": "article", "parent": id("leaf.oldPromo"),
        }),
    )
    .await
    .expect_err("the parent is in the trash");
    let foreign = create(&app, "ada", page(id("leaf.bHome"), "demo-en"))
        .await
        .expect_err("the parent is of another group");
    let not_enabled = create(&app, "ada", page(id("leaf.longPage"), "demo-nl"))
        .await
        .expect_err("the parent has no localization on demo-nl");

    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
    assert_eq!(unknown.to_json()["error"]["resource"], "leaf", "{unknown}");
    assert_eq!(reason(&trashed, ErrorKind::Conflict), "parent_trashed");
    let details = &trashed.to_json()["error"]["details"];
    assert_eq!(details["parent"], id("leaf.oldPromo"), "{details}");
    assert!(details["label"].is_string(), "{details}");
    assert_eq!(
        reason(&foreign, ErrorKind::NotAllowedHere),
        "other_site_group"
    );
    assert_eq!(
        reason(&not_enabled, ErrorKind::Conflict),
        "parent_not_enabled"
    );
    assert_eq!(
        not_enabled.to_json()["error"]["details"],
        json!({ "sites": ["demo-nl"] })
    );
    assert_eq!(audit_count(&app).await, audit);
}

#[laravel::test]
async fn check_slug_checks_a_slug_for_an_existing_leaf_on_its_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let leaf = |name: &str| -> oxleaf::id::LeafId { id(name).parse().expect("a leaf id") };
    let mut tx = app.storage().begin().await.expect("a transaction");

    let mut checked = Vec::new();
    for (name, slug) in [
        ("leaf.contact", "contact"),
        ("leaf.contact", "Contact Us"),
        ("leaf.home", ""),
    ] {
        checked.push(
            check_slug(&mut tx, leaf(name), "demo-en", slug)
                .await
                .unwrap_or_else(|error| panic!("{name} {slug:?}: {error}")),
        );
    }
    let mut refused = Vec::new();
    for (name, slug) in [
        ("leaf.contact", "services"),
        ("leaf.home", "start"),
        ("leaf.about", "admin"),
        ("leaf.about", "!!!"),
    ] {
        let error = check_slug(&mut tx, leaf(name), "demo-en", slug)
            .await
            .expect_err("the slug is refused");
        refused.push(slug_problem(&error).0);
    }
    let unknown = check_slug(&mut tx, leaf("leaf.oldPromo"), "demo-en", "x")
        .await
        .expect_err("a leaf in the trash");
    tx.rollback().await.expect("rolls back");

    assert_eq!(checked, ["contact", "contact-us", ""]);
    assert_eq!(
        refused,
        [
            "validation.slug.taken",
            "validation.slug.home",
            "validation.slug.reserved",
            "validation.slug.invalid"
        ]
    );
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
}

#[laravel::test]
async fn check_slug_checks_the_paths_of_the_descendants() {
    let app = tree::build().await;
    let home = created(
        &app,
        "root",
        tree_page("main-en", None, json!({ "fields": { "title": "Home" } })),
    )
    .await;
    let top = created(
        &app,
        "root",
        tree_page("main-en", Some(&leaf_of(&home)), json!({ "slug": "x" })),
    )
    .await;
    let mut parent = leaf_of(&top);
    for slug in [&"a".repeat(100); 9].into_iter().chain([&"b".repeat(100)]) {
        parent = leaf_of(
            &created(
                &app,
                "root",
                tree_page("main-en", Some(&parent), json!({ "slug": slug })),
            )
            .await,
        );
    }
    let deepest = app
        .as_user("root")
        .read_json("leaf_get", json!({ "leaf": parent, "site": "main-en" }))
        .await
        .expect("root reads the deepest leaf");
    let top_id: oxleaf::id::LeafId = leaf_of(&top).parse().expect("a leaf id");
    let mut tx = app.storage().begin().await.expect("a transaction");

    let fits = check_slug(&mut tx, top_id, "main-en", &"x".repeat(13)).await;
    let too_long = check_slug(&mut tx, top_id, "main-en", &"y".repeat(14))
        .await
        .expect_err("a descendant's path gets too long");
    tx.rollback().await.expect("rolls back");

    assert_eq!(
        deepest["path"].as_str().map(str::len),
        Some(1012),
        "{deepest}"
    );
    assert_eq!(fits.expect("1024 characters fit"), "x".repeat(13));
    assert_eq!(
        slug_problem(&too_long),
        (
            "validation.slug.pathTooLong".to_owned(),
            json!({ "max": 1024 })
        )
    );
}

/// `UpdateLeaf` of the slug of a leaf of the UX fixture on a site as a user, at the version the
/// user reads.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn save_slug(
    app: &TestApp,
    user: &str,
    leaf: &str,
    site: &str,
    slug: &str,
) -> Result<Value, Error> {
    let version = leaf_get(app, user, leaf, site)
        .await
        .unwrap_or_else(|error| panic!("{user} reads {leaf}: {error}"))["version"]
        .clone();
    app.as_user(user)
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": id(leaf), "site": site, "base_version": version, "slug": slug }),
        )
        .await
}

#[laravel::test]
async fn ac_ltree_27_a_slug_saved_with_a_live_version_leaves_the_paths_as_they_are() {
    let app = TestApp::fixture(Fixture::Ux).await;

    save_slug(&app, "paula", "leaf.about", "demo-en", "company")
        .await
        .expect("paula saves the slug");

    let about = leaf_get(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada reads about");
    assert_eq!(about["slug"], "company", "{about:#}");
    assert_eq!(about["path"], "/about");
    assert_eq!(localization(&about, "demo-en")["slug"], "about");
    let team = leaf_get(&app, "ada", "leaf.team", "demo-en")
        .await
        .expect("ada reads team");
    assert_eq!(team["path"], "/about/team");
}

#[laravel::test]
async fn ac_ltree_29_a_saved_slug_a_sibling_uses_is_taken() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = leaf_get(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect("paula reads contact")["version"]
        .clone();

    let error = save_slug(&app, "paula", "leaf.contact", "demo-en", "services")
        .await
        .expect_err("services is a sibling's slug");

    assert_eq!(slug_problem(&error).0, "validation.slug.taken");
    let after = leaf_get(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect("paula reads contact");
    assert_eq!(after["version"], before);
}

#[laravel::test]
async fn ac_ltree_31_the_home_leaf_keeps_its_empty_slug() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = save_slug(&app, "paula", "leaf.home", "demo-en", "start")
        .await
        .expect_err("the home leaf has no slug");

    assert_eq!(slug_problem(&error).0, "validation.slug.home");
}

#[laravel::test]
async fn a_slug_saved_without_a_live_version_moves_the_paths_below_it() {
    let app = tree::build().await;
    let home = created(
        &app,
        "root",
        tree_page("main-en", None, json!({ "fields": { "title": "Home" } })),
    )
    .await;
    let one = created(
        &app,
        "root",
        tree_page(
            "main-en",
            Some(&leaf_of(&home)),
            json!({ "fields": { "title": "One" } }),
        ),
    )
    .await;
    let two = created(
        &app,
        "root",
        tree_page(
            "main-en",
            Some(&leaf_of(&one)),
            json!({ "fields": { "title": "Two" } }),
        ),
    )
    .await;

    let saved = app
        .as_user("root")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": leaf_of(&one), "site": "main-en", "base_version": one["version"],
                "slug": "Uno Más",
            }),
        )
        .await
        .expect("root saves the slug");

    assert_eq!(saved["slug"], "uno-mas", "{saved:#}");
    assert_eq!(saved["path"], "/uno-mas");
    assert_eq!(saved["status"], "draft");
    let below = app
        .as_user("root")
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf_of(&two), "site": "main-en" }),
        )
        .await
        .expect("root reads two");
    assert_eq!(below["path"], "/uno-mas/two", "{below:#}");
    let entry = &app
        .as_system()
        .read_json("audit_list", json!({}))
        .await
        .expect("the system actor reads the audit log")["items"][0];
    assert_eq!(entry["details"]["slug_changed"], true, "{entry:#}");
    assert_eq!(entry["details"]["changed_fields"], json!([]));
}

#[laravel::test]
async fn apply_slug_checks_again_and_changes_nothing_for_the_current_slug() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let leaf = |name: &str| -> oxleaf::id::LeafId { id(name).parse().expect("a leaf id") };
    let mut tx = app.storage().begin().await.expect("a transaction");

    let same = apply_slug(&mut tx, leaf("leaf.about"), "demo-en", "about").await;
    let taken = apply_slug(&mut tx, leaf("leaf.about"), "demo-en", "services")
        .await
        .expect_err("a sibling uses it");
    let reserved = apply_slug(&mut tx, leaf("leaf.about"), "demo-en", "nl")
        .await
        .expect_err("the prefix of demo-nl");
    let changes = apply_slug(&mut tx, leaf("leaf.about"), "demo-en", "company")
        .await
        .expect("a free slug");
    tx.rollback().await.expect("rolls back");

    assert!(same.expect("the current slug").is_empty());
    assert_eq!(slug_problem(&taken).0, "validation.slug.taken");
    assert_eq!(slug_problem(&reserved).0, "validation.slug.reserved");
    let moved: Vec<(String, String, String)> = changes
        .iter()
        .map(|change| {
            (
                change.site.clone(),
                change.old_path.clone(),
                change.new_path.clone(),
            )
        })
        .collect();
    assert_eq!(
        moved,
        [
            (
                "demo-en".to_owned(),
                "/about".to_owned(),
                "/company".to_owned()
            ),
            (
                "demo-en".to_owned(),
                "/about/team".to_owned(),
                "/company/team".to_owned()
            ),
        ]
    );
    let about = leaf_get(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada reads about");
    assert_eq!(about["path"], "/about", "the transaction rolled back");
}

#[laravel::test]
async fn ac_ltree_28_a_pending_slug_takes_effect_on_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "paula", "leaf.about", "demo-en", "company")
        .await
        .expect("paula saves the slug");

    crate::publish::publish_now(&app, "paula", "leaf.about", "demo-en")
        .await
        .expect("paula publishes about");

    let about = leaf_get(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada reads about");
    assert_eq!(about["path"], "/company", "{about:#}");
    assert_eq!(localization(&about, "demo-en")["slug"], "company");
    let team = leaf_get(&app, "ada", "leaf.team", "demo-en")
        .await
        .expect("ada reads team");
    assert_eq!(team["path"], "/company/team");
    let dutch = leaf_get(&app, "ada", "leaf.about", "demo-nl")
        .await
        .expect("ada reads about on demo-nl");
    assert_eq!(dutch["path"], "/over-ons");
}

#[laravel::test]
async fn ac_ltree_30_the_second_publish_of_one_pending_slug_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "paula", "leaf.about", "demo-en", "offers")
        .await
        .expect("paula saves the slug of about");
    save_slug(&app, "paula", "leaf.services", "demo-en", "offers")
        .await
        .expect("paula saves the slug of services");
    crate::publish::publish_now(&app, "paula", "leaf.services", "demo-en")
        .await
        .expect("paula publishes services");

    let error = crate::publish::publish_now(&app, "paula", "leaf.about", "demo-en")
        .await
        .expect_err("services took offers first");

    let services = leaf_get(&app, "ada", "leaf.services", "demo-en")
        .await
        .expect("ada reads services");
    assert_eq!(services["path"], "/offers", "{services:#}");
    assert_eq!(slug_problem(&error).0, "validation.slug.taken");
    let about = leaf_get(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada reads about");
    assert_eq!(about["path"], "/about", "{about:#}");
    assert_eq!(about["status"], "changed");
}

#[laravel::test]
async fn a_pending_slug_takes_effect_when_the_live_version_is_removed() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "paula", "leaf.about", "demo-en", "company")
        .await
        .expect("paula saves the slug");

    crate::publish::unpublish_now(&app, "paula", "leaf.about", "demo-en")
        .await
        .expect("paula unpublishes about");

    let about = leaf_get(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada reads about");
    assert_eq!(about["path"], "/company", "{about:#}");
    assert_eq!(about["status"], "draft");
    let team = leaf_get(&app, "ada", "leaf.team", "demo-en")
        .await
        .expect("ada reads team");
    assert_eq!(team["path"], "/company/team");
}

/// `MoveLeaf` as a user: a leaf of the UX fixture under a parent (`None`: no `parent`), with more
/// input members.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn move_leaf(
    app: &TestApp,
    user: &str,
    leaf: &str,
    parent: Option<&str>,
    more: Value,
) -> Result<Value, Error> {
    let mut input = json!({ "leaf": leaf });
    if let Some(parent) = parent {
        input["parent"] = Value::from(parent);
    }
    input
        .as_object_mut()
        .expect("an object")
        .extend(more.as_object().expect("an object").clone());
    app.as_user(user).dispatch_json("leaf_move", input).await
}

/// `ReorderLeaf` as a user: a leaf of the UX fixture to a position.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn reorder(app: &TestApp, user: &str, leaf: &str, position: Value) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json(
            "leaf_reorder",
            json!({ "leaf": id(leaf), "position": position }),
        )
        .await
}

/// The children of a leaf of the UX fixture on a site as (symbolic name, path), in order; a child
/// that is none of `names` is named by its id.
async fn ordered(app: &TestApp, parent: &str, site: &str, names: &[&str]) -> Vec<(String, Value)> {
    children(app, &id(parent), site).await["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            let leaf = item["leaf"].as_str().expect("a leaf id");
            let name = names
                .iter()
                .find(|name| id(name) == leaf)
                .map_or_else(|| leaf.to_owned(), |name| (*name).to_owned());
            (name, item["path"].clone())
        })
        .collect()
}

/// The names of `ordered`.
fn names_of(children: &[(String, Value)]) -> Vec<&str> {
    children.iter().map(|(name, _)| name.as_str()).collect()
}

/// The `path` of a leaf of the UX fixture on a site, as `ada` reads it.
async fn path_of(app: &TestApp, leaf: &str, site: &str) -> Value {
    leaf_get(app, "ada", leaf, site)
        .await
        .unwrap_or_else(|error| panic!("ada reads {leaf} on {site}: {error}"))["path"]
        .clone()
}

#[laravel::test]
async fn ac_ltree_33_a_reorder_changes_the_order_on_every_site_and_no_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before_en = ordered(&app, "leaf.home", "demo-en", &HOME_CHILDREN).await;
    let before_nl = ordered(&app, "leaf.home", "demo-nl", &HOME_CHILDREN).await;

    reorder(
        &app,
        "paula",
        "leaf.contact",
        json!({ "before": id("leaf.services") }),
    )
    .await
    .expect("paula reorders contact");

    let expected = [
        "leaf.about",
        "leaf.contact",
        "leaf.services",
        "leaf.spring",
        "leaf.longPage",
        "leaf.news",
        "leaf.categories",
    ];
    for (site, before) in [("demo-nl", before_nl), ("demo-en", before_en)] {
        let after = ordered(&app, "leaf.home", site, &HOME_CHILDREN).await;
        assert_eq!(names_of(&after), expected, "{site}");
        for (name, path) in &after {
            let old = before
                .iter()
                .find(|(old, _)| old == name)
                .map(|(_, path)| path)
                .expect("the same children");
            assert_eq!(path, old, "{name} on {site}");
        }
    }
}

#[laravel::test]
async fn ac_ltree_34_reorders_place_first_last_and_after_and_a_new_leaf_goes_last() {
    let app = TestApp::fixture(Fixture::Ux).await;

    reorder(&app, "paula", "leaf.news", json!("first"))
        .await
        .expect("news first");
    reorder(&app, "paula", "leaf.about", json!("last"))
        .await
        .expect("about last");
    reorder(
        &app,
        "paula",
        "leaf.contact",
        json!({ "after": id("leaf.news") }),
    )
    .await
    .expect("contact after news");
    let extra = created(
        &app,
        "ada",
        tree_page(
            "demo-en",
            Some(id("leaf.home").as_str()),
            json!({ "fields": { "title": "Extra" } }),
        ),
    )
    .await;

    let after = ordered(&app, "leaf.home", "demo-en", &HOME_CHILDREN).await;
    let extra = leaf_of(&extra);
    assert_eq!(
        names_of(&after),
        [
            "leaf.news",
            "leaf.contact",
            "leaf.services",
            "leaf.spring",
            "leaf.longPage",
            "leaf.categories",
            "leaf.about",
            extra.as_str(),
        ]
    );
}

#[laravel::test]
async fn ac_ltree_37_a_leaf_never_moves_into_its_own_subtree() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let under_child = move_leaf(
        &app,
        "paula",
        &id("leaf.about"),
        Some(id("leaf.team").as_str()),
        json!({}),
    )
    .await
    .expect_err("team is below about");
    let under_itself = move_leaf(
        &app,
        "paula",
        &id("leaf.about"),
        Some(id("leaf.about").as_str()),
        json!({}),
    )
    .await
    .expect_err("about itself");

    assert_eq!(
        reason(&under_child, ErrorKind::NotAllowedHere),
        "own_subtree"
    );
    assert_eq!(
        reason(&under_itself, ErrorKind::NotAllowedHere),
        "own_subtree"
    );
    assert_eq!(path_of(&app, "leaf.about", "demo-en").await, "/about");
}

#[laravel::test]
async fn ac_ltree_38_the_home_leaf_stays_and_no_leaf_moves_to_the_routable_root() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let home = move_leaf(
        &app,
        "paula",
        &id("leaf.home"),
        Some(id("leaf.about").as_str()),
        json!({}),
    )
    .await
    .expect_err("the home leaf is fixed");
    let to_root = move_leaf(&app, "paula", &id("leaf.about"), None, json!({}))
        .await
        .expect_err("the routable root holds the home leaf");

    assert_eq!(reason(&home, ErrorKind::NotAllowedHere), "home_fixed");
    assert_eq!(reason(&to_root, ErrorKind::NotAllowedHere), "home_exists");
}

#[laravel::test]
async fn ac_ltree_39_a_parent_of_another_site_group_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = children(&app, &id("leaf.bHome"), "brand-b-en").await;

    let moved = move_leaf(
        &app,
        "ada",
        &id("leaf.about"),
        Some(id("leaf.bHome").as_str()),
        json!({}),
    )
    .await
    .expect_err("bHome is in brand-b");
    let made = create(
        &app,
        "ada",
        tree_page(
            "demo-en",
            Some(id("leaf.bHome").as_str()),
            json!({ "fields": { "title": "Across" } }),
        ),
    )
    .await
    .expect_err("bHome is in brand-b");

    assert_eq!(
        reason(&moved, ErrorKind::NotAllowedHere),
        "other_site_group"
    );
    assert_eq!(reason(&made, ErrorKind::NotAllowedHere), "other_site_group");
    assert_eq!(
        children(&app, &id("leaf.bHome"), "brand-b-en").await,
        before
    );
}

#[laravel::test]
async fn ac_ltree_40_a_move_keeps_to_the_allowed_child_types_and_its_side_of_the_tree() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let under_article = move_leaf(
        &app,
        "paula",
        &id("leaf.about"),
        Some(id("leaf.helloOxleaf").as_str()),
        json!({}),
    )
    .await
    .expect_err("an article takes no page");
    let settings = move_leaf(
        &app,
        "paula",
        &id("leaf.settings"),
        Some(id("leaf.home").as_str()),
        json!({}),
    )
    .await
    .expect_err("settings stays under /_data");

    assert_eq!(
        reason(&under_article, ErrorKind::NotAllowedHere),
        "child_type_not_allowed"
    );
    assert_eq!(
        reason(&settings, ErrorKind::NotAllowedHere),
        "data_boundary"
    );
}

#[laravel::test]
async fn ac_ltree_41_a_move_recomputes_the_paths_of_the_subtree_on_every_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let slugs = async |leaf: &str| -> Vec<(String, Value)> {
        let detail = leaf_get(&app, "ada", leaf, "demo-en")
            .await
            .expect("ada reads it");
        let mut slugs = vec![("draft".to_owned(), detail["slug"].clone())];
        for entry in detail["localizations"].as_array().expect("localizations") {
            slugs.push((
                entry["site"].as_str().expect("a site").to_owned(),
                entry["slug"].clone(),
            ));
        }
        slugs
    };
    let about_slugs = slugs("leaf.about").await;
    let team_slugs = slugs("leaf.team").await;

    move_leaf(
        &app,
        "paula",
        &id("leaf.about"),
        Some(id("leaf.services").as_str()),
        json!({}),
    )
    .await
    .expect("paula moves about");

    assert_eq!(
        path_of(&app, "leaf.about", "demo-en").await,
        "/services/about"
    );
    assert_eq!(
        path_of(&app, "leaf.about", "demo-nl").await,
        "/diensten/over-ons"
    );
    assert_eq!(
        path_of(&app, "leaf.team", "demo-en").await,
        "/services/about/team"
    );
    assert_eq!(slugs("leaf.about").await, about_slugs);
    assert_eq!(slugs("leaf.team").await, team_slugs);
    let under = ordered(&app, "leaf.services", "demo-en", &["leaf.about"]).await;
    assert_eq!(
        under.last().map(|(name, _)| name.as_str()),
        Some("leaf.about")
    );
}

#[laravel::test]
async fn ac_ltree_42_a_slug_a_sibling_under_the_new_parent_uses_rejects_the_move() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let taker = created(
        &app,
        "ada",
        tree_page(
            "demo-en",
            Some(id("leaf.home").as_str()),
            json!({ "slug": "team" }),
        ),
    )
    .await;

    let error = move_leaf(
        &app,
        "paula",
        &id("leaf.team"),
        Some(id("leaf.home").as_str()),
        json!({}),
    )
    .await
    .expect_err("team is taken under home");

    assert_eq!(reason(&error, ErrorKind::Conflict), "slug_taken");
    assert_eq!(
        error.to_json()["error"]["details"]["clashes"],
        json!([{ "site": "demo-en", "slug": "team", "path": "/team", "taken_by": leaf_of(&taker) }])
    );
    assert_eq!(path_of(&app, "leaf.team", "demo-en").await, "/about/team");
}

#[laravel::test]
async fn ac_ltree_43_the_new_parent_must_be_enabled_where_the_leaf_is() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let about = move_leaf(
        &app,
        "paula",
        &id("leaf.about"),
        Some(id("leaf.longPage").as_str()),
        json!({}),
    )
    .await
    .expect_err("longPage has no localization on demo-nl");
    let about_en = path_of(&app, "leaf.about", "demo-en").await;
    let about_nl = path_of(&app, "leaf.about", "demo-nl").await;
    let team = move_leaf(
        &app,
        "paula",
        &id("leaf.team"),
        Some(id("leaf.longPage").as_str()),
        json!({}),
    )
    .await;

    assert_eq!(reason(&about, ErrorKind::Conflict), "parent_not_enabled");
    assert_eq!(
        about.to_json()["error"]["details"]["sites"],
        json!(["demo-nl"])
    );
    assert_eq!((about_en, about_nl), (json!("/about"), json!("/over-ons")));
    team.expect("team is localized on demo-en only");
    assert_eq!(
        path_of(&app, "leaf.team", "demo-en").await,
        "/long-page/team"
    );
}

#[laravel::test]
async fn ac_ltree_44_plan_move_lists_every_changed_path_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let leaf = |name: &str| -> oxleaf::id::LeafId { id(name).parse().expect("a leaf id") };
    let mut tx = app.storage().begin().await.expect("a transaction");

    let plan = oxleaf::site::tree::plan_move(
        &mut tx,
        leaf("leaf.about"),
        oxleaf::site::tree::Parent::Leaf(leaf("leaf.services")),
        oxleaf::site::tree::Position::Last,
    )
    .await
    .expect("the move is allowed");
    let seen = oxleaf::storage::StorageRead::head(&tx, leaf("leaf.about"), "demo-en")
        .await
        .expect("a read")
        .and_then(|summary| summary.path);
    tx.rollback().await.expect("rolls back");

    let changes: Vec<(oxleaf::id::LeafId, &str, &str, &str)> = plan
        .changes
        .iter()
        .map(|change| {
            (
                change.leaf,
                change.site.as_str(),
                change.old_path.as_str(),
                change.new_path.as_str(),
            )
        })
        .collect();
    assert_eq!(
        changes,
        [
            (leaf("leaf.about"), "demo-en", "/about", "/services/about"),
            (
                leaf("leaf.team"),
                "demo-en",
                "/about/team",
                "/services/about/team"
            ),
            (
                leaf("leaf.about"),
                "demo-nl",
                "/over-ons",
                "/diensten/over-ons"
            ),
        ]
    );
    assert_eq!(seen.as_deref(), Some("/about"));
    assert_eq!(path_of(&app, "leaf.about", "demo-en").await, "/about");
}

#[laravel::test]
async fn ac_ltree_48_a_move_to_a_reserved_url_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl = created(
        &app,
        "ada",
        tree_page(
            "demo-en",
            Some(id("leaf.about").as_str()),
            json!({ "slug": "nl" }),
        ),
    )
    .await;
    assert_eq!(nl["path"], "/about/nl");

    let error = move_leaf(
        &app,
        "paula",
        &leaf_of(&nl),
        Some(id("leaf.home").as_str()),
        json!({}),
    )
    .await
    .expect_err("/nl is the prefix of demo-nl");

    assert_eq!(reason(&error, ErrorKind::Conflict), "path_reserved");
    let after = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf_of(&nl), "site": "demo-en" }),
        )
        .await
        .expect("ada reads the leaf");
    assert_eq!(after["path"], "/about/nl");
}

#[laravel::test]
async fn ac_ltree_49_a_move_to_the_current_parent_only_changes_the_place() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let leaf = |name: &str| -> oxleaf::id::LeafId { id(name).parse().expect("a leaf id") };
    let before_en = path_of(&app, "leaf.contact", "demo-en").await;
    let before_nl = path_of(&app, "leaf.contact", "demo-nl").await;
    let mut tx = app.storage().begin().await.expect("a transaction");
    let plan = oxleaf::site::tree::plan_move(
        &mut tx,
        leaf("leaf.contact"),
        oxleaf::site::tree::Parent::Leaf(leaf("leaf.home")),
        oxleaf::site::tree::Position::First,
    )
    .await
    .expect("the move is allowed");
    tx.rollback().await.expect("rolls back");

    move_leaf(
        &app,
        "paula",
        &id("leaf.contact"),
        Some(id("leaf.home").as_str()),
        json!({ "position": "first" }),
    )
    .await
    .expect("paula moves contact first");

    let order = ordered(&app, "leaf.home", "demo-en", &HOME_CHILDREN).await;
    assert_eq!(names_of(&order).first(), Some(&"leaf.contact"));
    assert_eq!(path_of(&app, "leaf.contact", "demo-en").await, before_en);
    assert_eq!(path_of(&app, "leaf.contact", "demo-nl").await, before_nl);
    assert!(plan.changes.is_empty(), "{:?}", plan.changes);
}

#[laravel::test]
async fn ac_ltree_50_a_non_routable_leaf_moves_to_data_without_a_parent() {
    let app = tree::build().await;
    let lists = created(
        &app,
        "root",
        json!({ "site": "main-en", "content_type": "folder", "fields": { "title": "Lists" } }),
    )
    .await;
    let colours = created(
        &app,
        "root",
        json!({
            "site": "main-en", "content_type": "item", "parent": leaf_of(&lists),
            "fields": { "title": "Colours" },
        }),
    )
    .await;
    assert_eq!(colours["path"], "/_data/lists/colours");

    move_leaf(&app, "root", &leaf_of(&colours), None, json!({}))
        .await
        .expect("root moves colours under /_data");

    let detail = app
        .as_user("root")
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf_of(&colours), "site": "main-en" }),
        )
        .await
        .expect("root reads colours");
    assert_eq!(detail["path"], "/_data/colours");
}

#[laravel::test]
async fn ac_ltree_55_a_move_that_makes_a_path_too_long_is_refused() {
    let app = tree::build().await;
    let deepest = chain(&app, &vec!["a".repeat(100); 10]).await;
    let home = tree_list(
        &app,
        "root",
        json!({ "site": "main-en", "root": "routable" }),
    )
    .await
    .expect("root lists the root")["items"][0]["leaf"]
        .as_str()
        .expect("the home leaf")
        .to_owned();
    let short = created(
        &app,
        "root",
        tree_page(
            "main-en",
            Some(home.as_str()),
            json!({ "slug": "c".repeat(14) }),
        ),
    )
    .await;

    let error = move_leaf(
        &app,
        "root",
        &leaf_of(&short),
        Some(deepest.as_str()),
        json!({}),
    )
    .await
    .expect_err("the path would have 1025 characters");

    assert_eq!(reason(&error, ErrorKind::Conflict), "path_too_long");
    let paths = error.to_json()["error"]["details"]["paths"].clone();
    let paths = paths.as_array().expect("paths");
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(paths[0]["leaf"], leaf_of(&short));
    assert_eq!(paths[0]["site"], "main-en");
    let detail = app
        .as_user("root")
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf_of(&short), "site": "main-en" }),
        )
        .await
        .expect("root reads the leaf");
    assert_eq!(detail["path"], "/cccccccccccccc");
}

#[laravel::test]
async fn ac_ltree_20_a_disabled_leaf_keeps_its_slug_reserved() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");

    let error = create(
        &app,
        "ada",
        json!({
            "site": "demo-nl", "content_type": "page", "parent": id("leaf.home"),
            "slug": "diensten",
        }),
    )
    .await
    .expect_err("the disabled services keeps diensten");

    assert_eq!(slug_problem(&error).0, "validation.slug.taken");
}

/// The `localizations` entry of a leaf of the UX fixture for a site, as `ada` reads it on
/// `demo-en`.
async fn localization_of(app: &TestApp, leaf: &str, site: &str) -> Value {
    let detail = leaf_get(app, "ada", leaf, "demo-en")
        .await
        .unwrap_or_else(|error| panic!("{leaf}: {error}"));
    detail["localizations"]
        .as_array()
        .expect("localizations")
        .iter()
        .find(|entry| entry["site"] == site)
        .unwrap_or_else(|| panic!("no entry for {site}: {detail:#}"))
        .clone()
}

#[laravel::test]
async fn ac_ltree_19_a_trashed_leaf_does_not_hold_its_slug() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = created(
        &app,
        "ada",
        json!({
            "content_type": "article",
            "parent": id("leaf.news"),
            "site": "demo-en",
            "slug": "old-promo",
            "fields": { "title": "Old promo again" },
        }),
    )
    .await;

    assert_eq!(output["path"], "/news/old-promo", "{output:#}");
}

#[laravel::test]
async fn ac_ltree_35_a_position_must_name_a_sibling_outside_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = children(&app, &id("leaf.home"), "demo-en").await;

    for position in [
        json!({ "before": id("leaf.team") }),
        json!({ "before": id("leaf.contact") }),
        json!({ "after": id("leaf.oldPromo") }),
    ] {
        let error = reorder(&app, "paula", "leaf.contact", position.clone())
            .await
            .expect_err("no sibling");
        assert_eq!(
            reason(&error, ErrorKind::NotAllowedHere),
            "not_a_sibling",
            "{position}"
        );
    }
    assert_eq!(children(&app, &id("leaf.home"), "demo-en").await, before);
}

#[laravel::test]
async fn ac_ltree_47_no_leaf_is_created_under_a_parent_in_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.longPage")
        .await
        .expect("deleted");

    let error = create(
        &app,
        "ada",
        json!({
            "content_type": "page",
            "parent": id("leaf.longPage"),
            "site": "demo-en",
            "fields": { "title": "Orphan" },
        }),
    )
    .await
    .expect_err("the parent is in the trash");

    assert_eq!(reason(&error, ErrorKind::Conflict), "parent_trashed");
}

#[laravel::test]
async fn ac_ltree_51_a_restored_leaf_returns_to_its_path_and_place() {
    let app = TestApp::fixture(Fixture::Ux).await;

    crate::bin::restore_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect("restored");

    let detail = leaf_get(&app, "ada", "leaf.oldPromo", "demo-en")
        .await
        .expect("back");
    assert_eq!(detail["path"], "/news/old-promo");
    assert_eq!(
        localization_of(&app, "leaf.oldPromo", "demo-en").await["state"],
        "enabled"
    );
    assert_eq!(
        localization_of(&app, "leaf.oldPromo", "demo-nl").await["state"],
        "absent"
    );
    let news = children(&app, &id("leaf.news"), "demo-en").await;
    let last = news["items"]
        .as_array()
        .expect("items")
        .last()
        .expect("a child")
        .clone();
    assert_eq!(last["leaf"], id("leaf.oldPromo"), "{news:#}");
}

#[laravel::test]
async fn ac_ltree_52_a_restored_leaf_follows_its_parent_s_new_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.team")
        .await
        .expect("deleted");
    app.as_user("paula")
        .dispatch_json(
            "leaf_move",
            json!({ "leaf": id("leaf.about"), "parent": id("leaf.services") }),
        )
        .await
        .expect("about moves under services");

    crate::bin::restore_as(&app, "paula", "leaf.team")
        .await
        .expect("restored");

    let team = leaf_get(&app, "ada", "leaf.team", "demo-en")
        .await
        .expect("team");
    assert_eq!(team["path"], "/services/about/team");
}

#[laravel::test]
async fn ac_ltree_53_a_restored_leaf_under_a_disabled_parent_is_disabled_through_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.team")
        .await
        .expect("deleted");
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
        )
        .await
        .expect("about is disabled");

    crate::bin::restore_as(&app, "paula", "leaf.team")
        .await
        .expect("restored");
    let between = localization_of(&app, "leaf.team", "demo-en").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
        )
        .await
        .expect("about is enabled again");
    let after = localization_of(&app, "leaf.team", "demo-en").await;

    assert_eq!(between["state"], "disabled", "{between:#}");
    assert_eq!(between["disabled_via"], id("leaf.about"), "{between:#}");
    assert_eq!(after["state"], "enabled", "{after:#}");
}

#[laravel::test]
async fn ac_ltree_56_a_parent_search_leaves_out_parents_a_move_can_never_take() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let search = async |move_of: &str, q: &str| {
        tree_list(
            &app,
            "ada",
            json!({ "site": "demo-en", "panel": "pages", "q": q, "move_of": id(move_of) }),
        )
        .await
        .expect("ada may search the panel")["total"]
            .clone()
    };

    // About has documents on demo-en and demo-nl; Team is its child; Long page is on demo-en only.
    let descendant = search("leaf.about", "team").await;
    let one_site_only = search("leaf.about", "long").await;
    let without = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "pages", "q": "long" }),
    )
    .await
    .expect("ada may search the panel")["total"]
        .clone();
    // Team is on demo-en only, where About has a document too.
    let fits = search("leaf.team", "about").await;
    let refused = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "pages", "move_of": id("leaf.about") }),
    )
    .await
    .expect_err("move_of without q");

    assert_eq!(descendant, 0);
    assert_eq!(one_site_only, 0);
    assert_eq!(without, 1);
    assert_eq!(fits, 1);
    assert_eq!(refused.kind, ErrorKind::InvalidInput, "{refused}");
}

/// `leaf_get` as `root` for a leaf of the schema `Owned` on `shop-en`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn owned_get(app: &TestApp, name: &str) -> Result<Value, Error> {
    app.as_user("root")
        .read_json(
            "leaf_get",
            json!({ "leaf": owned::id(name).to_string(), "site": "shop-en" }),
        )
        .await
}

/// The path and the `shop-en` URL of a leaf of the schema `Owned`, as `root` reads them.
async fn owned_place(app: &TestApp, name: &str) -> (Value, Value) {
    let detail = owned_get(app, name)
        .await
        .unwrap_or_else(|error| panic!("root reads {name}: {error}"));
    let url = detail["localizations"]
        .as_array()
        .expect("localizations")
        .iter()
        .find(|entry| entry["site"] == "shop-en")
        .expect("a shop-en entry")["url"]
        .clone();
    (detail["path"].clone(), url)
}

/// `MoveLeaf` as `root` for a leaf of the schema `Owned`, to a parent of it or the root.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the action's result, whose error is oxleaf::Error"
)]
async fn owned_move(app: &TestApp, name: &str, parent: Option<&str>) -> Result<Value, Error> {
    let parent = parent.map(|parent| owned::id(parent).to_string());
    move_leaf(
        app,
        "root",
        &owned::id(name).to_string(),
        parent.as_deref(),
        json!({}),
    )
    .await
}

#[laravel::test]
async fn ac_ltree_57_an_owned_child_leaf_has_a_path_and_no_url() {
    let app = owned::build().await;

    assert_eq!(
        owned_place(&app, "owned.chair").await,
        (json!("/chair"), json!("http://shop.test/chair"))
    );
    assert_eq!(
        owned_place(&app, "owned.red").await,
        (json!("/chair/red"), Value::Null)
    );
    assert_eq!(
        owned_place(&app, "owned.matte").await,
        (json!("/chair/red/matte"), Value::Null)
    );
    let listed = tree_list(
        &app,
        "root",
        json!({ "site": "shop-en", "parent": owned::id("owned.chair").to_string() }),
    )
    .await
    .expect("root lists the chair's children");
    let items = listed["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{listed:#}");
    assert_eq!(items[0]["path"], "/chair/red");
    assert_eq!(items[0]["url"], Value::Null);
    assert_eq!(items[0]["has_children"], true);

    let blue = created(
        &app,
        "root",
        json!({
            "site": "shop-en", "content_type": "variant",
            "parent": owned::id("owned.chair").to_string(), "fields": { "title": "Blue" },
        }),
    )
    .await;
    assert_eq!(blue["path"], "/chair/blue");
    let page = create(
        &app,
        "root",
        json!({
            "site": "shop-en", "content_type": "page",
            "parent": owned::id("owned.red").to_string(), "fields": { "title": "Care" },
        }),
    )
    .await
    .expect_err("a page never goes under a variant");
    assert_eq!(
        reason(&page, ErrorKind::NotAllowedHere),
        "mixed_routability"
    );
}

#[laravel::test]
async fn ac_ltree_58_owned_children_and_pages_share_the_slugs_of_a_parent() {
    let app = owned::build().await;

    let error = create(
        &app,
        "root",
        json!({
            "site": "shop-en", "content_type": "page", "slug": "red",
            "parent": owned::id("owned.chair").to_string(), "fields": { "title": "Red" },
        }),
    )
    .await
    .expect_err("the variant red takes the slug");

    assert_eq!(slug_problem(&error).0, "validation.slug.taken");
}

#[laravel::test]
async fn ac_ltree_59_an_owned_child_moves_between_pages_without_redirects() {
    let app = owned::build().await;

    let moved = owned_move(&app, "owned.red", Some("owned.table"))
        .await
        .expect("root moves red to the table");
    let to_data = owned_move(&app, "owned.red", None)
        .await
        .expect_err("red stays in the page tree");
    let from_data = owned_move(&app, "owned.spare", Some("owned.chair"))
        .await
        .expect_err("spare stays under /_data");

    assert_eq!(moved["changes"], json!([]), "{moved:#}");
    assert_eq!(moved["redirects_created"], 0, "{moved:#}");
    assert_eq!(
        owned_place(&app, "owned.matte").await,
        (json!("/table/red/matte"), Value::Null)
    );
    for error in [&to_data, &from_data] {
        assert_eq!(reason(error, ErrorKind::NotAllowedHere), "data_boundary");
    }
}

#[laravel::test]
async fn ac_ltree_60_a_page_takes_its_owned_children_along_and_only_its_url_changes() {
    let app = owned::build().await;
    let shop = created(
        &app,
        "root",
        json!({
            "site": "shop-en", "content_type": "page",
            "parent": owned::id("owned.home").to_string(), "fields": { "title": "Shop" },
        }),
    )
    .await;

    let moved = move_leaf(
        &app,
        "root",
        &owned::id("owned.chair").to_string(),
        Some(leaf_of(&shop).as_str()),
        json!({}),
    )
    .await
    .expect("root moves the chair under the shop");

    assert_eq!(
        moved["changes"],
        json!([{
            "site": "shop-en", "leaf": owned::id("owned.chair").to_string(),
            "from": "/chair", "to": "/shop/chair",
        }]),
        "{moved:#}"
    );
    assert_eq!(moved["redirects_created"], 1, "{moved:#}");
    assert_eq!(
        owned_place(&app, "owned.red").await,
        (json!("/shop/chair/red"), Value::Null)
    );
}

#[laravel::test]
async fn ac_ltree_61_owned_children_go_to_the_trash_and_come_back_with_their_page() {
    let app = owned::build().await;
    let root = app.as_user("root");

    root.dispatch_json(
        "leaf_delete",
        json!({ "leaf": owned::id("owned.chair").to_string() }),
    )
    .await
    .expect("root deletes the chair");
    for name in ["owned.red", "owned.matte"] {
        let error = owned_get(&app, name)
            .await
            .expect_err("in the trash with the chair");
        assert_eq!(error.kind, ErrorKind::NotFound, "{name}: {error}");
    }
    root.dispatch_json(
        "leaf_restore",
        json!({ "leaf": owned::id("owned.chair").to_string() }),
    )
    .await
    .expect("root restores the chair");

    assert_eq!(
        owned_place(&app, "owned.matte").await,
        (json!("/chair/red/matte"), Value::Null)
    );
}

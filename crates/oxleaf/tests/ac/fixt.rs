//! FIXT: the fixtures.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the leaves part of the UX seed, the seed writer and the `OXLEAF_FIXTURE` switch; they
//! carry no AC ID. Every test runs on both databases.

use laravel::time::Timestamp;
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::editorial::Status;
use oxleaf::id::{AssetId, LeafId, RevisionId, TokenId, UserId};
use oxleaf::schema::{AssetFacts, LeafFacts, RefLookup, SchemaDescription, Tier};
use oxleaf::storage::{LocalizationState, ParentRef, StampActor, StampNames, StampSource, Variant};
use oxleaf::testing::seed::By;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{FIXTURE_PASSWORD, Fixture, TestApp, fixture_id};
use serde_json::{Value, json};

use crate::schemas::{harness_mini, lab};

/// The leaf of a symbolic name of the UX seed.
fn leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("a fixture id is never nil")
}

fn at(text: &str) -> Timestamp {
    text.parse().expect("a time")
}

/// A user actor of the UX seed with the names its stamps carry.
fn user(name: &str, display: &str) -> (StampActor, StampNames) {
    let id = UserId::from_uuid(fixture_id(name)).expect("never nil");
    (
        StampActor::User(id),
        StampNames {
            user: Some(id),
            name: Some(display.to_owned()),
            token_name: None,
        },
    )
}

/// The content agent with the names its stamps carry.
fn content_agent() -> (StampActor, StampNames) {
    (
        StampActor::Token(TokenId::from_uuid(fixture_id("token.contentAgent")).expect("never nil")),
        StampNames {
            user: Some(UserId::from_uuid(fixture_id("user.paula")).expect("never nil")),
            name: Some("Paula Publisher".to_owned()),
            token_name: Some("Content agent".to_owned()),
        },
    )
}

/// A lookup that knows no target: the save tier is checked without it.
struct KnowsNothing;

impl RefLookup for KnowsNothing {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        None
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

/// The 44 leaves of the UX seed in tree order.
fn ux_leaves() -> Vec<String> {
    let mut names: Vec<String> = [
        "leaf.home",
        "leaf.about",
        "leaf.team",
        "leaf.services",
        "leaf.contact",
        "leaf.spring",
        "leaf.longPage",
        "leaf.news",
        "leaf.helloOxleaf",
        "leaf.releaseNotes",
        "leaf.winterSale",
    ]
    .map(str::to_owned)
    .to_vec();
    names.extend((1..=22).map(|n| format!("leaf.generated{n:02}")));
    names.extend(
        [
            "leaf.oldPromo",
            "leaf.categories",
            "leaf.catProduct",
            "leaf.catEngineering",
            "leaf.catCommunity",
            "leaf.mainMenu",
            "leaf.settings",
            "leaf.bHome",
            "leaf.bAbout",
            "leaf.bNews",
            "leaf.bSettings",
        ]
        .map(str::to_owned),
    );
    names
}

#[laravel::test]
async fn ac_fixt_13_fixture_ids_are_fixed_version_5_uuids_that_the_app_knows() {
    let about = fixture_id("leaf.about");
    let again = fixture_id("leaf.about");
    let team = fixture_id("leaf.team");

    assert_eq!(about, again);
    assert_ne!(about, team);
    for id in [about, again, team] {
        assert_eq!(id.get_version_num(), 5, "{id}");
        // The RFC 9562 variant: the first hex digit of the fourth group is 8, 9, a or b.
        assert!(
            matches!(id.to_string().as_bytes()[19], b'8' | b'9' | b'a' | b'b'),
            "{id}"
        );
    }
    let app = TestApp::fixture(Fixture::Ux).await;
    assert_eq!(app.id("leaf.about"), about);
}

#[laravel::test]
async fn ac_fixt_15_the_fixture_password_and_the_fixture_agent_token_authenticate() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = oxleaf::auth::SignIn {
        email: "ada@oxleaf.test".to_owned(),
        password: FIXTURE_PASSWORD.into(),
    };

    let started = app
        .scope(async move || oxleaf::auth::sign_in(input).await)
        .await
        .expect("ada signs in");
    let identity = app
        .scope(async || oxleaf::auth::authenticate_token(FIXTURE_AGENT_TOKEN).await)
        .await
        .expect("the fixture token authenticates");

    assert_eq!(started.user.as_uuid(), fixture_id("user.ada"));
    assert_eq!(identity.token.as_uuid(), app.id("token.contentAgent"));
    assert_eq!(identity.owner.as_uuid(), fixture_id("user.paula"));
}

#[laravel::test]
async fn ac_fixt_16_an_unknown_fixture_stops_the_boot() {
    let failure = TestApp::builder()
        .env("OXLEAF_FIXTURE", "moon")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.message.contains(r#"unknown fixture "moon""#),
        "{}",
        failure.message
    );
}

/// The fixture's leaves: path, title and status per site; `None` where the leaf has no localization
/// ("—", disabled).
type Row = Option<(String, String, Status)>;

fn row(path: &str, title: &str, status: Status) -> Row {
    Some((path.to_owned(), title.to_owned(), status))
}

fn status_table() -> Vec<(String, &'static str, Row)> {
    use Status::{Changed, Draft, Published, Scheduled};
    let mut rows: Vec<(String, &'static str, Row)> = Vec::new();
    let mut both = |name: &str, en: Row, nl: Row| {
        rows.push((name.to_owned(), "demo-en", en));
        rows.push((name.to_owned(), "demo-nl", nl));
    };
    both(
        "leaf.home",
        row("/", "Home", Published),
        row("/", "Home", Published),
    );
    both(
        "leaf.about",
        row("/about", "About us", Published),
        row("/over-ons", "Over ons", Changed),
    );
    both("leaf.team", row("/about/team", "Team", Published), None);
    both(
        "leaf.services",
        row("/services", "Services", Changed),
        row("/diensten", "Diensten", Published),
    );
    both(
        "leaf.contact",
        row("/contact", "Contact", Draft),
        row("/contact", "Contact", Draft),
    );
    both(
        "leaf.spring",
        row("/spring-campaign", "Spring campaign", Scheduled),
        row("/lente-actie", "Lenteactie", Draft),
    );
    both(
        "leaf.longPage",
        row("/long-page", "Long page", Published),
        None,
    );
    both(
        "leaf.news",
        row("/news", "News", Published),
        row("/nieuws", "Nieuws", Published),
    );
    both(
        "leaf.categories",
        row("/categories", "Categories", Published),
        row("/categorieen", "Categorieën", Published),
    );
    both(
        "leaf.catProduct",
        row("/categories/product", "Product", Published),
        row("/categorieen/product", "Product", Published),
    );
    both(
        "leaf.catEngineering",
        row("/categories/engineering", "Engineering", Published),
        row("/categorieen/techniek", "Techniek", Published),
    );
    both(
        "leaf.catCommunity",
        row("/categories/community", "Community", Published),
        None,
    );
    both(
        "leaf.helloOxleaf",
        row("/news/hello-oxleaf", "Hello Oxleaf", Changed),
        row("/nieuws/hallo-oxleaf", "Hallo Oxleaf", Published),
    );
    both(
        "leaf.releaseNotes",
        row("/news/release-notes-0-1", "Release notes 0.1", Draft),
        None,
    );
    both(
        "leaf.winterSale",
        row("/news/winter-sale", "Winter sale", Published),
        row("/nieuws/winteractie", "Winteractie", Published),
    );
    for n in 1..=22 {
        both(
            &format!("leaf.generated{n:02}"),
            row(
                &format!("/news/generated-article-{n:02}"),
                &format!("Generated article {n:02}"),
                Published,
            ),
            None,
        );
    }
    both(
        "leaf.mainMenu",
        row("/_data/main-menu", "Main menu", Published),
        row("/_data/main-menu", "Hoofdmenu", Published),
    );
    both(
        "leaf.settings",
        row("/_data/settings", "Settings", Published),
        row("/_data/settings", "Instellingen", Published),
    );
    for (name, path, title) in [
        ("leaf.bHome", "/", "Brand B home"),
        ("leaf.bAbout", "/about", "About Brand B"),
        ("leaf.bNews", "/news", "News"),
        ("leaf.bSettings", "/_data/settings", "Settings"),
    ] {
        rows.push((name.to_owned(), "brand-b-en", row(path, title, Published)));
    }
    rows
}

#[laravel::test]
async fn the_ux_seed_holds_the_paths_titles_and_statuses_of_admin_ux_4_4() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();

    for (name, site, row) in status_table() {
        let head = storage
            .head(leaf(&app, &name), site)
            .await
            .expect("head reads")
            .unwrap_or_else(|| panic!("{name} has no row on {site}"));
        match row {
            Some((path, title, status)) => {
                assert_eq!(head.state, LocalizationState::Enabled, "{name} on {site}");
                assert_eq!(
                    head.path.as_deref(),
                    Some(path.as_str()),
                    "{name} on {site}"
                );
                assert_eq!(head.title, title, "{name} on {site}");
                assert_eq!(head.status, status, "{name} on {site}");
                assert!(head.reachable, "{name} on {site}");
                assert_eq!(head.trashed_in, None, "{name} on {site}");
            }
            None => {
                assert_eq!(head.state, LocalizationState::Absent, "{name} on {site}");
                assert_eq!(head.status, Status::Disabled, "{name} on {site}");
            }
        }
    }
}

#[laravel::test]
async fn the_ux_seed_has_the_tree_of_completion_1() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let check = async |name: &str, site: &str, parent: ParentRef, position: u32, depth: u32| {
        let head = storage
            .head(leaf(&app, name), site)
            .await
            .expect("head reads")
            .unwrap_or_else(|| panic!("{name} has no row on {site}"));
        assert_eq!(
            (head.parent, head.position, head.depth),
            (parent, position, depth),
            "{name} on {site}"
        );
        assert_eq!(
            head.site_group,
            if site == "brand-b-en" {
                "brand-b"
            } else {
                "demo"
            }
        );
    };
    let home = ParentRef::Leaf(leaf(&app, "leaf.home"));
    let news = ParentRef::Leaf(leaf(&app, "leaf.news"));
    let categories = ParentRef::Leaf(leaf(&app, "leaf.categories"));
    let b_home = ParentRef::Leaf(leaf(&app, "leaf.bHome"));

    check("leaf.home", "demo-en", ParentRef::SiteRoot, 0, 1).await;
    for (position, name) in [
        "leaf.about",
        "leaf.services",
        "leaf.contact",
        "leaf.spring",
        "leaf.longPage",
        "leaf.news",
        "leaf.categories",
    ]
    .iter()
    .enumerate()
    {
        check(name, "demo-en", home, position as u32, 2).await;
    }
    let about = ParentRef::Leaf(leaf(&app, "leaf.about"));
    check("leaf.team", "demo-en", about, 0, 3).await;
    let mut children: Vec<String> = ["leaf.helloOxleaf", "leaf.releaseNotes", "leaf.winterSale"]
        .map(str::to_owned)
        .to_vec();
    children.extend((1..=22).map(|n| format!("leaf.generated{n:02}")));
    // `leaf.oldPromo`, the last child, keeps its position in the trash.
    children.push("leaf.oldPromo".to_owned());
    for (position, name) in children.iter().enumerate() {
        check(name, "demo-en", news, position as u32, 3).await;
    }
    for (position, name) in [
        "leaf.catProduct",
        "leaf.catEngineering",
        "leaf.catCommunity",
    ]
    .iter()
    .enumerate()
    {
        check(name, "demo-en", categories, position as u32, 3).await;
    }
    check("leaf.mainMenu", "demo-nl", ParentRef::DataRoot, 0, 1).await;
    check("leaf.settings", "demo-nl", ParentRef::DataRoot, 1, 1).await;
    check("leaf.bHome", "brand-b-en", ParentRef::SiteRoot, 0, 1).await;
    check("leaf.bAbout", "brand-b-en", b_home, 0, 2).await;
    check("leaf.bNews", "brand-b-en", b_home, 1, 2).await;
    check("leaf.bSettings", "brand-b-en", ParentRef::DataRoot, 0, 1).await;
}

#[laravel::test]
async fn the_ux_seed_has_the_revisions_of_admin_ux_4_5() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let ada = user("user.ada", "Ada Admin");
    let paula = user("user.paula", "Paula Publisher");
    let eddie = user("user.eddie", "Eddie Editor");
    let agent = content_agent();
    type Expected<'a> = (
        u32,
        &'a str,
        &'a (StampActor, StampNames),
        StampSource,
        &'a str,
    );
    let cases: [(&str, &str, Vec<Expected<'_>>); 5] = [
        (
            "services",
            "demo-en",
            vec![
                (
                    3,
                    "updated",
                    &eddie,
                    StampSource::Admin,
                    "2026-11-28T14:00:00Z",
                ),
                (
                    2,
                    "published",
                    &paula,
                    StampSource::Admin,
                    "2026-11-20T09:30:00Z",
                ),
                (
                    1,
                    "created",
                    &ada,
                    StampSource::Admin,
                    "2026-11-20T09:00:00Z",
                ),
            ],
        ),
        (
            "helloOxleaf",
            "demo-en",
            vec![
                (
                    3,
                    "updated",
                    &agent,
                    StampSource::Mcp,
                    "2026-11-27T07:15:00Z",
                ),
                (
                    2,
                    "published",
                    &paula,
                    StampSource::Admin,
                    "2026-11-21T08:30:00Z",
                ),
                (
                    1,
                    "created",
                    &ada,
                    StampSource::Admin,
                    "2026-11-21T08:00:00Z",
                ),
            ],
        ),
        (
            "spring",
            "demo-en",
            vec![
                (
                    2,
                    "scheduled",
                    &paula,
                    StampSource::Admin,
                    "2026-11-29T09:00:00Z",
                ),
                (
                    1,
                    "created",
                    &paula,
                    StampSource::Admin,
                    "2026-11-29T08:45:00Z",
                ),
            ],
        ),
        (
            "about",
            "demo-nl",
            vec![
                (3, "updated", &ada, StampSource::Cli, "2026-11-10T09:10:00Z"),
                (
                    2,
                    "published",
                    &ada,
                    StampSource::Cli,
                    "2026-11-10T09:05:00Z",
                ),
                (1, "created", &ada, StampSource::Cli, "2026-11-10T09:00:00Z"),
            ],
        ),
        (
            "home",
            "demo-en",
            vec![
                (
                    2,
                    "published",
                    &ada,
                    StampSource::Cli,
                    "2026-11-10T09:05:00Z",
                ),
                (1, "created", &ada, StampSource::Cli, "2026-11-10T09:00:00Z"),
            ],
        ),
    ];
    for (name, site, expected) in cases {
        let id = leaf(&app, &format!("leaf.{name}"));
        let revisions = storage.revisions(id, site).await.expect("revisions read");
        let found: Vec<_> = revisions
            .iter()
            .map(|meta| {
                (
                    meta.number,
                    meta.event.as_str(),
                    (&meta.actor, &meta.actor_names),
                    meta.source,
                    meta.created_at,
                )
            })
            .collect();
        let wanted: Vec<_> = expected
            .iter()
            .map(|(number, event, (actor, names), source, time)| {
                (*number, *event, (actor, names), *source, at(time))
            })
            .collect();
        assert_eq!(found, wanted, "{name} on {site}");
        for meta in &revisions {
            let symbol = format!("revision.{name}.{site}.{}", meta.number);
            assert_eq!(meta.id.as_uuid(), app.id(&symbol), "{symbol}");
            assert_eq!(meta.autosave_run, None, "{symbol}");
            let details = if meta.event == "scheduled" {
                json!({ "publish_at": "2026-12-08T09:00:00Z", "unpublish_at": null })
            } else {
                json!({})
            };
            assert_eq!(meta.details, Some(details), "{symbol}");
        }
    }
    assert_eq!(
        RevisionId::from_uuid(app.id("revision.services.demo-en.3")).expect("never nil"),
        RevisionId::from_uuid(fixture_id("revision.services.demo-en.3")).expect("never nil")
    );
}

#[laravel::test]
async fn the_ux_seed_sets_the_revision_pointers_and_stamps_the_actions_would_set() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let head = async |name: &str, site: &str| {
        storage
            .head(leaf(&app, name), site)
            .await
            .expect("head reads")
            .expect("a row")
    };

    // (draft, live, scheduled) pointers and the last revision.
    let pointers = [
        ("leaf.services", "demo-en", Some(3), Some(2), None, 3),
        ("leaf.helloOxleaf", "demo-en", Some(3), Some(2), None, 3),
        ("leaf.spring", "demo-en", Some(2), None, Some(2), 2),
        ("leaf.about", "demo-nl", Some(3), Some(2), None, 3),
        ("leaf.home", "demo-en", Some(2), Some(2), None, 2),
        ("leaf.contact", "demo-en", Some(1), None, None, 1),
        ("leaf.spring", "demo-nl", Some(1), None, None, 1),
    ];
    for (name, site, draft, live, scheduled, last) in pointers {
        let head = head(name, site).await;
        assert_eq!(
            (
                head.draft_revision,
                head.live_revision,
                head.scheduled_revision,
                head.last_revision
            ),
            (draft, live, scheduled, last),
            "{name} on {site}"
        );
    }

    let services = head("leaf.services", "demo-en").await;
    let (eddie, eddie_names) = user("user.eddie", "Eddie Editor");
    assert_eq!(services.draft_actor, Some(eddie));
    assert_eq!(services.draft_actor_names, eddie_names);
    assert_eq!(services.draft_updated_at, Some(at("2026-11-28T14:00:00Z")));
    assert_eq!(services.published_at, Some(at("2026-11-20T09:30:00Z")));
    // Created, then saved once: version 2.
    assert_eq!(services.version, oxleaf::storage::Version::new(2));
    let hello = head("leaf.helloOxleaf", "demo-en").await;
    let (agent, agent_names) = content_agent();
    assert_eq!(hello.draft_actor, Some(agent));
    assert_eq!(hello.draft_actor_names, agent_names);
    assert_eq!(hello.live_title.as_deref(), Some("Hello Oxleaf"));
    let spring = head("leaf.spring", "demo-en").await;
    assert!(spring.has_scheduled);
    assert!(!spring.has_live);
    let home = head("leaf.home", "demo-en").await;
    assert_eq!(home.published_at, Some(at("2026-11-10T09:05:00Z")));
    assert_eq!(home.version, Some(oxleaf::storage::Version::FIRST));
}

#[laravel::test]
async fn leaf_old_promo_is_in_the_trash_as_it_was_published() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let old_promo = leaf(&app, "leaf.oldPromo");

    let head = storage
        .head(old_promo, "demo-en")
        .await
        .expect("head reads")
        .expect("a trashed leaf still answers a point read");
    assert_eq!(head.trashed_in, Some(old_promo));
    assert_eq!(head.status, Status::Published);
    assert_eq!(head.title, "Old promo");
    assert_eq!(head.path.as_deref(), Some("/news/old-promo"));
    let nl = storage
        .head(old_promo, "demo-nl")
        .await
        .expect("head reads")
        .expect("a placeholder");
    assert_eq!(nl.state, LocalizationState::Absent);
    assert!(
        storage
            .load(old_promo, "demo-en", Variant::Draft)
            .await
            .expect("load reads")
            .is_none()
    );
    let revisions = storage
        .revisions(old_promo, "demo-en")
        .await
        .expect("revisions read");
    let events: Vec<&str> = revisions.iter().map(|meta| meta.event.as_str()).collect();
    assert_eq!(events, ["published", "created"]);
    let trashed = app
        .database()
        .query(
            "SELECT id FROM oxleaf_leaves WHERE trashed_in IS NOT NULL",
            &[],
        )
        .await;
    assert_eq!(trashed.len(), 1);
}

#[laravel::test]
async fn the_ux_seed_writes_44_leaves_and_ends_at_fixture_now() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let database = app.database();

    assert_eq!(database.count("oxleaf_leaves").await, 44);
    // 40 leaves of `demo` on two sites and 4 of `brand-b` on one; 57 are localizations.
    assert_eq!(database.count("oxleaf_localizations").await, 84);
    let absent = database
        .query(
            "SELECT leaf_id FROM oxleaf_localizations WHERE state = 'absent'",
            &[],
        )
        .await;
    assert_eq!(absent.len(), 27);
    // 57 working drafts, 52 live versions, 1 scheduled snapshot.
    assert_eq!(database.count("oxleaf_documents").await, 110);
    // 57 created, 52 published, 3 updated, 1 scheduled.
    assert_eq!(database.count("oxleaf_revisions").await, 113);
    assert_eq!(
        oxleaf::clock::Clock::now(app.clock()),
        at(oxleaf::testing::FIXTURE_NOW)
    );
    for name in ux_leaves() {
        assert_eq!(app.id(&name), fixture_id(&name), "{name}");
    }
}

#[laravel::test]
async fn the_ux_seed_holds_the_agent_token_of_admin_ux_4_9() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let database = app.database();

    let rows = database
        .query(
            "SELECT id, user_id, name, secret_hash, created_at, expires_at, last_used_at \
             FROM oxleaf_tokens",
            &[],
        )
        .await;

    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({
            "id": fixture_id("token.contentAgent").to_string(),
            "user_id": fixture_id("user.paula").to_string(),
            "name": "Content agent",
            "secret_hash": sha256_hex(FIXTURE_AGENT_TOKEN),
            "created_at": "2026-11-26T12:00:00.000Z",
            "expires_at": "2026-12-26T12:00:00.000Z",
            "last_used_at": "2026-11-27T07:15:00.000Z",
        })]
    );
    let list = app
        .as_user("paula")
        .read_json("token_list", json!({}))
        .await
        .expect("paula's tokens");
    assert_eq!(
        list["items"][0]["scopes"],
        json!({ "demo-en": ["view", "edit"], "demo-nl": ["view", "edit"] })
    );
    // The content agent's revision and audit entry carry the names of the token store.
    let hello = leaf(&app, "leaf.helloOxleaf");
    let revisions = app
        .storage()
        .revisions(hello, "demo-en")
        .await
        .expect("revisions");
    let (actor, names) = content_agent();
    assert_eq!(
        (revisions[0].actor, &revisions[0].actor_names),
        (actor, &names)
    );
    assert_eq!(
        oxleaf::clock::Clock::now(app.clock()),
        at(oxleaf::testing::FIXTURE_NOW)
    );
}

/// The lowercase hex SHA-256 of a text: how a token's secret is stored.
fn sha256_hex(text: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[laravel::test]
async fn every_document_of_the_ux_seed_passes_the_save_tier_and_every_live_version_both() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let description = app.resolve::<SchemaDescription>();

    let mut checked = 0;
    for name in ux_leaves() {
        let id = leaf(&app, &name);
        for summary in storage.localizations(id).await.expect("localizations read") {
            if summary.state == LocalizationState::Absent {
                continue;
            }
            let site = summary.site.as_str();
            // A trashed leaf has no set read: its documents are its revisions.
            let documents = if summary.trashed_in.is_some() {
                let revisions = storage.revisions(id, site).await.expect("revisions read");
                let mut documents = Vec::new();
                for meta in revisions {
                    let revision = storage
                        .revision(id, site, meta.number)
                        .await
                        .expect("revision reads")
                        .expect("a revision");
                    documents.push((revision.document, meta.event == "published"));
                }
                documents
            } else {
                let mut documents = vec![(
                    storage
                        .load(id, site, Variant::Draft)
                        .await
                        .expect("load reads")
                        .expect("a working draft")
                        .document,
                    false,
                )];
                if summary.has_live {
                    documents.push((
                        storage
                            .load(id, site, Variant::Live)
                            .await
                            .expect("load reads")
                            .expect("a live version")
                            .document,
                        true,
                    ));
                }
                documents
            };
            for (document, live) in documents {
                let problems = description
                    .problems(&summary.content_type, &document.fields, &KnowsNothing)
                    .expect("a known content type");
                let blocking: Vec<_> = problems
                    .iter()
                    .filter(|problem| live || problem.tier == Tier::Save)
                    .collect();
                assert!(blocking.is_empty(), "{name} on {site}: {blocking:?}");
                // Every field of the content type is in the document: blank plus values.
                let def = description
                    .content_type(&summary.content_type)
                    .expect("a content type");
                for field in &def.fields {
                    assert!(
                        document.fields.contains_key(&field.handle),
                        "{name} on {site} lacks {}",
                        field.handle
                    );
                }
                checked += 1;
            }
        }
    }
    // 57 working drafts and 52 live versions; the trashed leaf's two revisions stand for its
    // draft and its live version.
    assert_eq!(checked, 109);
}

#[laravel::test]
async fn every_revision_of_the_ux_seed_has_the_id_of_its_symbolic_name() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();

    let mut revisions = 0;
    for name in ux_leaves() {
        let id = leaf(&app, &name);
        let short = name.strip_prefix("leaf.").expect("a leaf name");
        for summary in storage.localizations(id).await.expect("localizations read") {
            let site = summary.site.as_str();
            for meta in storage.revisions(id, site).await.expect("revisions read") {
                let symbol = format!("revision.{short}.{site}.{}", meta.number);
                assert_eq!(meta.id.as_uuid(), app.id(&symbol), "{symbol}");
                assert_eq!(meta.id.as_uuid(), fixture_id(&symbol), "{symbol}");
                revisions += 1;
            }
        }
    }
    assert_eq!(revisions, 113);
}

#[laravel::test]
async fn the_ux_seed_gives_blocks_their_fixed_uids_on_every_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = leaf(&app, "leaf.about");
    let uids = |document: &oxleaf::storage::Document| -> Vec<String> {
        document.fields["blocks"]
            .as_array()
            .expect("blocks")
            .iter()
            .map(|block| block["_uid"].as_str().expect("a uid").to_owned())
            .collect()
    };
    let expected: Vec<String> = [
        "uid.aboutHero",
        "uid.aboutText",
        "uid.aboutColumns",
        "uid.aboutQuote",
        "uid.aboutCta",
    ]
    .iter()
    .map(|name| app.id(name).to_string())
    .collect();

    for site in ["demo-en", "demo-nl"] {
        for variant in [Variant::Draft, Variant::Live] {
            let stored = storage
                .load(about, site, variant)
                .await
                .expect("load reads")
                .expect("a document");
            assert_eq!(uids(&stored.document), expected, "{site} {variant:?}");
        }
    }
    let quote =
        |document: &oxleaf::storage::Document| document.fields["blocks"][3]["quote"].clone();
    let nl_draft = storage
        .load(about, "demo-nl", Variant::Draft)
        .await
        .expect("load reads")
        .expect("a draft");
    let nl_live = storage
        .load(about, "demo-nl", Variant::Live)
        .await
        .expect("load reads")
        .expect("a live version");
    assert_eq!(
        quote(&nl_draft.document),
        json!("Snel in gebruik, snel live.")
    );
    assert_ne!(quote(&nl_draft.document), quote(&nl_live.document));
    assert_eq!(
        nl_draft.document.fields["blocks"][0]["heading"],
        "Over Oxleaf"
    );
    assert_eq!(
        nl_draft.document.fields["blocks"][4]["link"]["leaf"],
        json!(app.id("leaf.contact").to_string())
    );

    let long_page = storage
        .load(leaf(&app, "leaf.longPage"), "demo-en", Variant::Draft)
        .await
        .expect("load reads")
        .expect("a draft");
    let blocks = long_page.document.fields["blocks"]
        .as_array()
        .expect("blocks");
    assert_eq!(blocks.len(), 60);
    assert_eq!(blocks[4]["_type"], "columns");
    assert_eq!(blocks[5]["_type"], "image");
    assert_eq!(
        blocks[5]["image"],
        json!(app.id("asset.heroMountains").to_string())
    );
    assert_eq!(
        blocks[4]["columns"][0]["_uid"],
        json!(app.id("uid.longPage05.col1").to_string())
    );
}

#[laravel::test]
#[should_panic(expected = "unknown fixture name: leaf.nope")]
async fn an_unknown_name_panics() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let _ = app.id("leaf.nope");
}

#[laravel::test]
async fn an_app_without_a_seed_knows_no_name_and_holds_no_leaf() {
    let app = TestApp::builder()
        .configure(oxleaf::testing::ux::configure)
        .env(
            "OXLEAF_SITE_BRAND_B_EN_URL",
            "http://brand-b.localhost:8000",
        )
        .build()
        .await;

    assert_eq!(app.database().count("oxleaf_leaves").await, 0);
    let unknown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.id("leaf.about")));
    assert!(unknown.is_err());
}

#[laravel::test]
async fn a_seed_loads_into_an_app_whose_registration_came_from_configure() {
    let app = TestApp::builder()
        .configure(oxleaf::testing::ux::configure)
        .env(
            "OXLEAF_SITE_BRAND_B_EN_URL",
            "http://brand-b.localhost:8000",
        )
        .seed(Fixture::Ux)
        .build()
        .await;

    assert_eq!(app.database().count("oxleaf_leaves").await, 44);
    assert_eq!(app.id("leaf.services"), fixture_id("leaf.services"));
}

#[laravel::test]
async fn a_fixture_app_gives_brand_b_its_own_origin() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<oxleaf::site::SiteRegistry>();

    let origin = |site: &str| registry.site(site).expect("a site").origin().to_owned();
    assert_eq!(origin("demo-en"), "http://localhost:8000");
    assert_eq!(origin("demo-nl"), "http://localhost:8000");
    assert_eq!(origin("brand-b-en"), "http://brand-b.localhost:8000");
}

#[laravel::test]
async fn a_test_seeds_a_leaf_through_the_seed_writer() {
    let app = TestApp::builder().configure(lab::configure).build().await;
    let ada = By::User("user.ada");
    let agent = By::Token("token.contentAgent");

    {
        let mut seed = app.seed();
        seed.at("2026-11-10T09:00:00Z");
        seed.leaf(
            "leaf.lab.root",
            "folder",
            None,
            "lab-en",
            "",
            json!({ "title": "Root" }),
            ada,
        )
        .await;
        seed.leaf(
            "leaf.lab.conf",
            "datum",
            None,
            "lab-en",
            "conf",
            json!({ "name": "Conf", "value": "@id:leaf.lab.root" }),
            ada,
        )
        .await;
        seed.at("2026-11-10T09:05:00Z");
        seed.publish("leaf.lab.root", "lab-en", ada).await;
        seed.localize(
            "leaf.lab.root",
            "lab-nl",
            "",
            json!({ "title": "Wortel" }),
            ada,
        )
        .await;
        seed.source(oxleaf::action::Source::Mcp)
            .at("2026-11-11T10:00:00Z");
        seed.save(
            "leaf.lab.root",
            "lab-en",
            json!({ "title": "Root 2" }),
            agent,
        )
        .await;
    }

    let storage = app.storage();
    let root = LeafId::from_uuid(app.id("leaf.lab.root")).expect("never nil");
    assert_eq!(root.as_uuid(), fixture_id("leaf.lab.root"));
    let head = storage
        .head(root, "lab-en")
        .await
        .expect("head reads")
        .expect("a row");
    assert_eq!(head.status, Status::Changed);
    assert_eq!(head.title, "Root 2");
    assert_eq!(head.live_title.as_deref(), Some("Root"));
    assert_eq!(head.parent, ParentRef::SiteRoot);
    assert_eq!(head.published_at, Some(at("2026-11-10T09:05:00Z")));
    assert_eq!(
        (head.draft_revision, head.live_revision),
        (Some(3), Some(2))
    );
    let revisions = storage.revisions(root, "lab-en").await.expect("revisions");
    let found: Vec<_> = revisions
        .iter()
        .map(|meta| {
            (
                meta.number,
                meta.event.as_str(),
                meta.source,
                meta.created_at,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (3, "updated", StampSource::Mcp, at("2026-11-11T10:00:00Z")),
            (2, "published", StampSource::Cli, at("2026-11-10T09:05:00Z")),
            (1, "created", StampSource::Cli, at("2026-11-10T09:00:00Z")),
        ]
    );
    assert_eq!(revisions[0].actor_names, content_agent().1);
    assert_eq!(
        revisions[0].id.as_uuid(),
        fixture_id("revision.lab.root.lab-en.3")
    );
    let nl = storage
        .head(root, "lab-nl")
        .await
        .expect("head reads")
        .expect("a row");
    assert_eq!((nl.status, nl.title.as_str()), (Status::Draft, "Wortel"));

    // `"@id:<name>"` became the UUID of the name; the datum sits under `/_data`.
    let conf = LeafId::from_uuid(app.id("leaf.lab.conf")).expect("never nil");
    let stored = storage
        .load(conf, "lab-en", Variant::Draft)
        .await
        .expect("load reads")
        .expect("a draft");
    assert_eq!(stored.summary.parent, ParentRef::DataRoot);
    assert_eq!(
        stored.document.fields["value"],
        Value::String(root.to_string())
    );
    assert_eq!(app.id("user.ada"), fixture_id("user.ada"));
    // The clock stands where the seed left it.
    assert_eq!(
        oxleaf::clock::Clock::now(app.clock()),
        at("2026-11-11T10:00:00Z")
    );
}

#[laravel::test]
async fn ac_fixt_30_a_seed_written_through_the_seed_writer_records_no_audit_entry_and_no_write() {
    let app = harness_mini::builder().build().await;
    {
        let mut seed = app.seed();
        seed.at("2026-11-10T09:00:00Z");
        seed.leaf(
            "leaf.lab.a",
            "note",
            None,
            "lab-en",
            "a",
            json!({ "title": "A" }),
            By::User("user.uma"),
        )
        .await;
        seed.publish("leaf.lab.a", "lab-en", By::User("user.uma"))
            .await;
    }
    let a = fixture_id("leaf.lab.a").to_string();
    let uma = app.as_user("uma");

    let detail = uma
        .read_json("leaf_get", json!({ "leaf": a, "site": "lab-en" }))
        .await
        .expect("uma reads the leaf");
    let revisions = uma
        .read_json("revision_list", json!({ "leaf": a, "site": "lab-en" }))
        .await
        .expect("uma lists the revisions");
    let audit = app
        .resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("the audit log reads");

    assert_eq!(detail["leaf"], a, "{detail:#}");
    assert_eq!(detail["status"], "published", "{detail:#}");
    let times: Vec<&Value> = revisions["items"]
        .as_array()
        .expect("an items array")
        .iter()
        .map(|item| &item["at"])
        .collect();
    assert_eq!(times, ["2026-11-10T09:00:00Z", "2026-11-10T09:00:00Z"]);
    assert_eq!(audit.total, 0);
    assert!(audit.items.is_empty());
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

#[laravel::test]
#[should_panic(expected = "seed does not fit this app's schema")]
async fn a_seed_whose_fields_the_schema_rejects_panics() {
    let app = TestApp::builder().configure(lab::configure).build().await;

    app.seed()
        .leaf(
            "leaf.lab.root",
            "folder",
            None,
            "lab-en",
            "",
            json!({ "title": "Root", "nope": 1 }),
            By::User("user.ada"),
        )
        .await;
}

#[laravel::test]
async fn oxleaf_fixture_ux_registers_the_ux_fixture_in_place_of_the_apps_own() {
    for value in ["ux", "bench-10k"] {
        let app = TestApp::builder()
            .configure(lab::configure)
            .env("OXLEAF_FIXTURE", value)
            .build()
            .await;

        let description = app.resolve::<SchemaDescription>();
        let handles: Vec<&str> = description
            .content_types()
            .iter()
            .map(|def| def.handle.as_str())
            .collect();
        assert_eq!(
            handles,
            ["article", "category", "menu", "page", "settings"],
            "{value}"
        );
        let registry = app.resolve::<oxleaf::site::SiteRegistry>();
        let sites: Vec<&str> = registry.sites().map(|site| site.handle()).collect();
        assert_eq!(sites, ["demo-en", "demo-nl", "brand-b-en"], "{value}");
        assert_eq!(
            registry.site("brand-b-en").expect("brand-b-en").origin(),
            "http://brand-b.localhost:8000"
        );
        // The variable switches the registration, not the content.
        assert_eq!(app.database().count("oxleaf_leaves").await, 0);
    }
}

#[laravel::test]
async fn the_bench_10k_seed_is_known_by_name_to_the_load_command_and_to_test_mode() {
    // A known seed into a database that holds content: refused as not empty, not as unknown.
    let loaded = TestApp::fixture(Fixture::Ux).await;
    let output = loaded.command(&["oxleaf:fixture:load", "bench-10k"]).await;
    assert_eq!(output.exit_code, 11, "{output:?}");
    assert!(
        output.stderr.contains("the database is not empty"),
        "{output:?}"
    );

    // `OXLEAF_FIXTURE=bench-10k` makes test mode serve that seed: its id map holds the UX seed's
    // names and the generated ones.
    let app = TestApp::builder()
        .configure(lab::configure)
        .env("OXLEAF_FIXTURE", "bench-10k")
        .build()
        .await;
    let response = app
        .request("GET", "/__oxleaf/test/fixture-ids")
        .send()
        .await;
    assert_eq!(response.status, 200);
    let text = response.text();
    assert!(text.starts_with("{\n  \"") && text.ends_with("\"\n}\n"));
    let ids = response.json();
    let ids = ids.as_object().expect("an object");
    for name in [
        "leaf.about",
        "revision.services.demo-en.3",
        "leaf.bench.root",
        "leaf.bench.cat07",
        "leaf.bench.article08980",
        "uid.bench.105.3.1.0",
        "revision.bench.article00010.demo-en.3",
    ] {
        assert_eq!(ids[name], json!(fixture_id(name).to_string()), "{name}");
    }
    let generated = ids
        .keys()
        .filter(|name| name.starts_with("leaf.bench."))
        .count();
    assert_eq!(generated, 10_000);
    assert_eq!(
        ids.keys().filter(|name| name.starts_with("leaf.")).count(),
        10_044
    );
}

#[laravel::test]
async fn oxleaf_fixture_is_ignored_when_empty_or_outside_test_mode() {
    let empty = TestApp::builder()
        .configure(lab::configure)
        .env("OXLEAF_FIXTURE", "")
        .build()
        .await;
    assert!(
        empty
            .resolve::<SchemaDescription>()
            .content_type("folder")
            .is_some()
    );

    let off = TestApp::builder()
        .configure(lab::configure)
        .env("OXLEAF_TEST_MODE", "0")
        .env("OXLEAF_FIXTURE", "moon")
        .try_build()
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    assert!(
        off.resolve::<SchemaDescription>()
            .content_type("folder")
            .is_some()
    );
}

/// `tests/e2e/fixture-ids.json` is the id map of the UX seed, byte for byte: every symbolic name,
/// sorted, two-space indentation, a final newline.
#[test]
fn the_committed_fixture_ids_file_is_the_id_map_of_the_ux_seed() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/e2e/fixture-ids.json");
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let expected = oxleaf::testing::ux::fixture_ids_json();

    if committed != expected {
        let read = |text: &str| -> std::collections::BTreeMap<String, String> {
            serde_json::from_str(text).unwrap_or_default()
        };
        let (committed_map, expected_map) = (read(&committed), read(&expected));
        let missing: Vec<&String> = expected_map
            .keys()
            .filter(|name| committed_map.get(*name) != expected_map.get(*name))
            .collect();
        let extra: Vec<&String> = committed_map
            .keys()
            .filter(|name| !expected_map.contains_key(*name))
            .collect();
        panic!(
            "{} differs from oxleaf::testing::ux::fixture_ids_json(): missing or different {missing:?}, \
             not in the map {extra:?} (or only the formatting differs)",
            path.display()
        );
    }
}

/// An app built from `Fixture::Ux` knows every name of the id map, the parts that load later
/// included (`id`).
#[laravel::test]
async fn the_ux_app_knows_every_name_of_the_id_map() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for (name, id) in oxleaf::testing::ux::fixture_ids() {
        assert_eq!(app.id(&name), id, "{name}");
    }
    assert_eq!(app.id("asset.office"), fixture_id("asset.office"));
    assert_eq!(
        app.id("redirect.oldContact"),
        fixture_id("redirect.oldContact")
    );
}

/// The working draft of `leaf.contact` (`demo-en`) as `ada` reads it.
async fn contact(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": fixture_id("leaf.contact"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads contact")
}

#[laravel::test]
async fn ac_fixt_29_fixture_reset_undoes_a_save() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = contact(&app).await;
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": fixture_id("leaf.contact"),
                "site": "demo-en",
                "base_version": before["version"],
                "fields": { "title": "Contact us" },
            }),
        )
        .await
        .expect("eddie saves contact");
    assert_eq!(contact(&app).await["fields"]["title"], "Contact us");

    let reset = app.command(&["oxleaf:fixture:reset"]).await;

    assert_eq!(reset.exit_code, 0, "{reset:?}");
    let after = contact(&app).await;
    assert_eq!(after["fields"]["title"], "Contact");
    assert_eq!(after["version"], before["version"]);
}

// The UX fixture as a whole, read through the read operations as `ada` reads it.

/// A read as `ada`, which must succeed.
async fn read_as_ada(app: &TestApp, operation: &str, input: Value) -> Value {
    app.as_user("ada")
        .read_json(operation, input.clone())
        .await
        .unwrap_or_else(|error| panic!("{operation} {input}: {error}"))
}

/// The `leaf` members of a page's items.
fn item_leaves(page: &Value) -> Vec<Value> {
    page["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {page}"))
        .iter()
        .map(|item| item["leaf"].clone())
        .collect()
}

/// The UUIDs of symbolic names as the reads return them.
fn uuids<S: AsRef<str>>(names: &[S]) -> Vec<Value> {
    names
        .iter()
        .map(|name| json!(fixture_id(name.as_ref()).to_string()))
        .collect()
}

#[laravel::test]
async fn ac_fixt_01_the_tree_has_the_order_of_the_ux_fixture() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let children = async |parent: &str| {
        read_as_ada(
            &app,
            "tree_list",
            json!({ "site": "demo-en", "parent": fixture_id(parent) }),
        )
        .await
    };

    let home = children("leaf.home").await;
    let news = children("leaf.news").await;
    let categories = children("leaf.categories").await;

    assert_eq!(
        item_leaves(&home),
        uuids(&[
            "leaf.about",
            "leaf.services",
            "leaf.contact",
            "leaf.spring",
            "leaf.longPage",
            "leaf.news",
            "leaf.categories",
        ]),
        "{home:#}"
    );
    let news_children = item_leaves(&news);
    assert_eq!(news_children.len(), 25, "{news:#}");
    assert_eq!(news["total"], 25, "{news:#}");
    assert_eq!(
        news_children[..4],
        uuids(&[
            "leaf.helloOxleaf",
            "leaf.releaseNotes",
            "leaf.winterSale",
            "leaf.generated01",
        ])[..],
        "{news:#}"
    );
    assert_eq!(
        item_leaves(&categories),
        uuids(&[
            "leaf.catProduct",
            "leaf.catEngineering",
            "leaf.catCommunity"
        ]),
        "{categories:#}"
    );
}

#[laravel::test]
async fn ac_fixt_02_every_leaf_has_the_path_title_and_status_of_the_ux_fixture() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for (name, site, row) in status_table() {
        let detail = read_as_ada(
            &app,
            "leaf_get",
            json!({ "leaf": fixture_id(&name), "site": site }),
        )
        .await;
        match row {
            Some((path, title, status)) => {
                assert_eq!(detail["path"], json!(path), "{name} on {site}");
                assert_eq!(detail["title"], json!(title), "{name} on {site}");
                assert_eq!(detail["status"], json!(status), "{name} on {site}");
            }
            None => assert_eq!(detail["status"], "disabled", "{name} on {site}"),
        }
    }
    for name in ["leaf.bHome", "leaf.bAbout", "leaf.bNews", "leaf.bSettings"] {
        let detail = read_as_ada(
            &app,
            "leaf_get",
            json!({ "leaf": fixture_id(name), "site": "brand-b-en" }),
        )
        .await;
        assert_eq!(detail["status"], "published", "{name}");
    }
}

/// A revision as the AC compares it: number, event, actor, source and time.
fn revision(number: u32, event: &str, actor: &Value, source: &str, at: &str) -> Value {
    json!({ "number": number, "event": event, "actor": actor, "source": source, "at": at })
}

#[laravel::test]
async fn ac_fixt_03_the_revisions_are_those_of_the_ux_fixture() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let user = |name: &str, display: &str| json!({ "kind": "user", "user": fixture_id(name).to_string(), "name": display });
    let ada = user("user.ada", "Ada Admin");
    let paula = user("user.paula", "Paula Publisher");
    let eddie = user("user.eddie", "Eddie Editor");
    let agent = json!({
        "kind": "token",
        "user": fixture_id("user.paula").to_string(),
        "name": "Paula Publisher",
        "token": fixture_id("token.contentAgent").to_string(),
        "token_name": "Content agent",
    });
    let cases = [
        (
            "leaf.services",
            "demo-en",
            vec![
                revision(3, "updated", &eddie, "admin", "2026-11-28T14:00:00Z"),
                revision(2, "published", &paula, "admin", "2026-11-20T09:30:00Z"),
                revision(1, "created", &ada, "admin", "2026-11-20T09:00:00Z"),
            ],
        ),
        (
            "leaf.helloOxleaf",
            "demo-en",
            vec![
                revision(3, "updated", &agent, "mcp", "2026-11-27T07:15:00Z"),
                revision(2, "published", &paula, "admin", "2026-11-21T08:30:00Z"),
                revision(1, "created", &ada, "admin", "2026-11-21T08:00:00Z"),
            ],
        ),
        (
            "leaf.spring",
            "demo-en",
            vec![
                revision(2, "scheduled", &paula, "admin", "2026-11-29T09:00:00Z"),
                revision(1, "created", &paula, "admin", "2026-11-29T08:45:00Z"),
            ],
        ),
        (
            "leaf.about",
            "demo-nl",
            vec![
                revision(3, "updated", &ada, "cli", "2026-11-10T09:10:00Z"),
                revision(2, "published", &ada, "cli", "2026-11-10T09:05:00Z"),
                revision(1, "created", &ada, "cli", "2026-11-10T09:00:00Z"),
            ],
        ),
        (
            "leaf.home",
            "demo-en",
            vec![
                revision(2, "published", &ada, "cli", "2026-11-10T09:05:00Z"),
                revision(1, "created", &ada, "cli", "2026-11-10T09:00:00Z"),
            ],
        ),
    ];

    for (name, site, expected) in cases {
        let page = read_as_ada(
            &app,
            "revision_list",
            json!({ "leaf": fixture_id(name), "site": site }),
        )
        .await;
        let found: Vec<Value> = page["items"]
            .as_array()
            .unwrap_or_else(|| panic!("no items: {page}"))
            .iter()
            .map(|item| {
                let actor = item["actor"]
                    .as_object()
                    .expect("an actor")
                    .iter()
                    .filter(|(_, value)| !value.is_null())
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect::<serde_json::Map<String, Value>>();
                json!({
                    "number": item["number"],
                    "event": item["event"],
                    "actor": actor,
                    "source": item["source"],
                    "at": item["at"],
                })
            })
            .collect();
        assert_eq!(found, expected, "{name} on {site}: {page:#}");
    }
}

#[laravel::test]
async fn ac_fixt_04_the_audit_log_holds_the_ten_entries_of_the_ux_fixture() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = read_as_ada(&app, "audit_list", json!({})).await;

    let mut items = page["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {page}"))
        .clone();
    assert_eq!(items.len(), 10, "{page:#}");
    assert_eq!(page["total"], 10, "{page:#}");
    // Newest first in the list; the fixture numbers them oldest first.
    items.reverse();
    let expected = [
        ("2026-11-20T09:00:00Z", "user.ada", "admin", "created"),
        ("2026-11-20T09:30:00Z", "user.paula", "admin", "published"),
        ("2026-11-21T08:00:00Z", "user.ada", "admin", "created"),
        ("2026-11-21T08:30:00Z", "user.paula", "admin", "published"),
        (
            "2026-11-25T10:00:00Z",
            "user.ada",
            "admin",
            "asset_uploaded",
        ),
        (
            "2026-11-26T12:00:00Z",
            "user.paula",
            "admin",
            "token_created",
        ),
        (
            "2026-11-27T07:15:00Z",
            "token.contentAgent",
            "mcp",
            "updated",
        ),
        ("2026-11-28T14:00:00Z", "user.eddie", "admin", "updated"),
        (
            "2026-11-29T09:00:00Z",
            "user.paula",
            "admin",
            "scheduled_publish",
        ),
        ("2026-11-30T16:00:00Z", "user.ada", "cli", "user_invited"),
    ];
    for (n, (item, (at, actor, source, code))) in items.iter().zip(expected).enumerate() {
        let seq = n + 1;
        assert_eq!(item["seq"], json!(seq), "{item:#}");
        assert_eq!(item["at"], json!(at), "entry {seq}: {item:#}");
        assert_eq!(item["source"], json!(source), "entry {seq}: {item:#}");
        assert_eq!(item["code"], json!(code), "entry {seq}: {item:#}");
        let actor_id = if actor.starts_with("token.") {
            &item["actor"]["token"]
        } else {
            &item["actor"]["user"]
        };
        assert_eq!(
            actor_id,
            &json!(fixture_id(actor).to_string()),
            "entry {seq}: {item:#}"
        );
    }
}

#[laravel::test]
async fn ac_fixt_05_users_token_redirects_and_trash_are_those_of_the_ux_fixture() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let users = read_as_ada(&app, "user_list", json!({})).await;
    let tokens = read_as_ada(
        &app,
        "token_list",
        json!({ "user": fixture_id("user.paula") }),
    )
    .await;
    let redirects = read_as_ada(&app, "redirect_list", json!({ "site": "demo-en" })).await;
    let trash = read_as_ada(&app, "trash_list", json!({})).await;

    let users = users["items"].as_array().expect("users");
    assert_eq!(users.len(), 8, "{users:#?}");
    let status_of = |name: &str| {
        let id = json!(fixture_id(name).to_string());
        users
            .iter()
            .find(|user| user["id"] == id)
            .unwrap_or_else(|| panic!("no user {name}"))["status"]
            .clone()
    };
    assert_eq!(status_of("user.ivy"), "invited");
    assert_eq!(status_of("user.dirk"), "deactivated");
    for name in [
        "user.ada",
        "user.paula",
        "user.eddie",
        "user.tess",
        "user.bob",
        "user.nora",
    ] {
        assert_eq!(status_of(name), "active", "{name}");
    }

    let tokens = tokens["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no tokens: {tokens}"));
    assert_eq!(tokens.len(), 1, "{tokens:#?}");
    assert_eq!(tokens[0]["name"], "Content agent");
    assert_eq!(tokens[0]["expires_at"], "2026-12-26T12:00:00Z");

    let froms: Vec<&Value> = redirects["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {redirects}"))
        .iter()
        .map(|redirect| &redirect["from"])
        .collect();
    assert_eq!(froms.len(), 2, "{redirects:#}");
    for from in ["/about-us", "/old-contact"] {
        assert!(froms.contains(&&json!(from)), "{from}: {redirects:#}");
    }

    let items = trash["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {trash}"));
    assert_eq!(items.len(), 2, "{trash:#}");
    let mut found: Vec<(Value, Value)> = items
        .iter()
        .map(|item| (item["kind"].clone(), item["id"].clone()))
        .collect();
    found.sort_by_key(|(kind, _)| kind.to_string());
    assert_eq!(
        found,
        [
            (
                json!("asset"),
                json!(fixture_id("asset.oldBanner").to_string())
            ),
            (
                json!("leaf"),
                json!(fixture_id("leaf.oldPromo").to_string())
            ),
        ],
        "{trash:#}"
    );
}

#[laravel::test]
async fn ac_fixt_06_the_library_assets_have_their_sizes_dimensions_and_derivatives() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let cases = [
        ("asset.heroMountains", 421_888_u64, Some((2400, 1600))),
        ("asset.teamAda", 131_072, Some((800, 800))),
        ("asset.office", 983_040, Some((1600, 900))),
        ("asset.unusedBanner", 65_536, Some((1200, 400))),
        ("asset.priceList", 225_280, None),
    ];

    for (name, bytes, size) in cases {
        let id = fixture_id(name);
        let asset = read_as_ada(&app, "asset_get", json!({ "asset": id })).await;
        let filename = asset["filename"].as_str().expect("a filename");
        let original = app.asset_root().join(format!("assets/{id}/{filename}"));
        let length = std::fs::metadata(&original)
            .unwrap_or_else(|error| panic!("{}: {error}", original.display()))
            .len();

        assert_eq!(length, bytes, "{name}");
        match size {
            Some((width, height)) => {
                assert_eq!(
                    (&asset["width"], &asset["height"]),
                    (&json!(width), &json!(height)),
                    "{name}"
                );
                let transforms: Vec<&Value> = asset["transforms"]
                    .as_array()
                    .expect("transforms")
                    .iter()
                    .map(|transform| &transform["transform"])
                    .collect();
                assert_eq!(
                    transforms,
                    [&json!("card"), &json!("square"), &json!("wide")],
                    "{name}: {asset:#}"
                );
                // `asset_get` lists every registered transform whether or not a derivative was
                // stored (`pending` without a row), so the Then needs the stored ones: each
                // transform has at least one derivative, every one `ready` with a URL and a size.
                for transform in asset["transforms"].as_array().expect("transforms") {
                    let derivatives = transform["derivatives"].as_array().expect("derivatives");
                    assert!(!derivatives.is_empty(), "{name}: {transform:#}");
                    for derivative in derivatives {
                        assert_eq!(derivative["state"], "ready", "{name}: {transform:#}");
                        assert!(derivative["url"].is_string(), "{name}: {transform:#}");
                        assert!(
                            derivative["size"].as_u64().is_some_and(|size| size > 0),
                            "{name}: {transform:#}"
                        );
                    }
                }
            }
            None => {
                assert_eq!(asset["width"], Value::Null, "{name}");
                assert_eq!(asset["transforms"], json!([]), "{name}");
            }
        }
    }
}

/// The `_uid`s of the top-level blocks of a document.
fn top_level_uids(detail: &Value) -> Vec<Value> {
    detail["fields"]["blocks"]
        .as_array()
        .unwrap_or_else(|| panic!("no blocks: {detail}"))
        .iter()
        .map(|block| block["_uid"].clone())
        .collect()
}

/// The quote of `leaf.about`'s Quote block.
fn about_quote(detail: &Value) -> Value {
    detail["fields"]["blocks"]
        .as_array()
        .expect("blocks")
        .iter()
        .find(|block| block["_type"] == "quote")
        .unwrap_or_else(|| panic!("no quote: {detail}"))["quote"]
        .clone()
}

#[laravel::test]
async fn ac_fixt_07_the_blocks_of_about_and_the_long_page_are_those_of_the_ux_fixture() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let get = async |name: &str, site: &str, variant: &str| {
        read_as_ada(
            &app,
            "leaf_get",
            json!({ "leaf": fixture_id(name), "site": site, "variant": variant }),
        )
        .await
    };

    let uids = uuids(&[
        "uid.aboutHero",
        "uid.aboutText",
        "uid.aboutColumns",
        "uid.aboutQuote",
        "uid.aboutCta",
    ]);
    for site in ["demo-en", "demo-nl"] {
        for variant in ["draft", "live"] {
            let detail = get("leaf.about", site, variant).await;
            assert_eq!(top_level_uids(&detail), uids, "{site} {variant}");
        }
    }
    let dutch_draft = get("leaf.about", "demo-nl", "draft").await;
    let dutch_live = get("leaf.about", "demo-nl", "live").await;
    assert_eq!(about_quote(&dutch_draft), "Snel in gebruik, snel live.");
    assert_ne!(about_quote(&dutch_live), about_quote(&dutch_draft));

    let long = get("leaf.longPage", "demo-en", "draft").await;
    let blocks = long["fields"]["blocks"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 60);
    assert_eq!(blocks[4]["_type"], "columns");
    assert_eq!(blocks[5]["_type"], "image");
}

/// Everything AC-FIXT-08 compares, read on one app; `storage().stats()` without `backend` and
/// `database_bytes`.
async fn parity_reads(app: &TestApp) -> Vec<(String, Value)> {
    let ada = app.as_user("ada");
    let mut reads = Vec::new();
    let names: Vec<String> = oxleaf::testing::ux::fixture_ids()
        .into_keys()
        .filter(|name| name.starts_with("leaf."))
        .collect();
    assert_eq!(names.len(), 44);
    for name in names {
        for site in ["demo-en", "demo-nl", "brand-b-en"] {
            let result = ada
                .read_json(
                    "leaf_get",
                    json!({ "leaf": fixture_id(&name), "site": site }),
                )
                .await
                .unwrap_or_else(|error| error.to_json());
            reads.push((format!("leaf_get {name} {site}"), result));
        }
    }
    for operation in ["asset_list", "user_list", "audit_list"] {
        let result = ada
            .read_json(operation, json!({}))
            .await
            .unwrap_or_else(|error| panic!("{operation}: {error}"));
        reads.push((operation.to_owned(), result));
    }
    let stats = app.storage().stats().await.expect("stats");
    let stats = oxleaf::storage::StorageStats {
        backend: oxleaf::storage::Backend::Sqlite,
        database_bytes: None,
        ..stats
    };
    reads.push(("stats".to_owned(), json!(format!("{stats:?}"))));
    reads
}

#[laravel::test]
async fn ac_fixt_08_the_ux_seed_reads_the_same_on_sqlite_and_on_postgres() {
    // The comparison needs both databases at once; the Postgres run is the one in which the
    // harness's cluster is sure to run.
    oxleaf::testing::skip_unless_db!(oxleaf::testing::Db::Postgres);
    let sqlite = TestApp::builder()
        .fixture(Fixture::Ux)
        .db(oxleaf::testing::Db::Sqlite)
        .build()
        .await;
    let postgres = TestApp::builder()
        .fixture(Fixture::Ux)
        .db(oxleaf::testing::Db::Postgres)
        .build()
        .await;

    let on_sqlite = parity_reads(&sqlite).await;
    let on_postgres = parity_reads(&postgres).await;

    assert_eq!(on_sqlite.len(), on_postgres.len());
    for ((what, left), (_, right)) in on_sqlite.iter().zip(&on_postgres) {
        assert_eq!(left, right, "{what}");
    }
}

/// An empty, migrated database with `OXLEAF_FIXTURE=ux`, as the `inertia-vue` project starts the
/// `starter` binary before it loads the seed.
async fn empty_ux_app() -> TestApp {
    TestApp::builder().env("OXLEAF_FIXTURE", "ux").build().await
}

#[laravel::test]
async fn ac_fixt_09_the_starter_binary_loads_the_ux_seed_with_current_indexes() {
    let app = empty_ux_app().await;

    let loaded = app
        .bin("starter")
        .args(&["oxleaf:fixture:load", "ux"])
        .run()
        .await;
    let check = app
        .bin("starter")
        .args(&["oxleaf:index:rebuild", "--check"])
        .run()
        .await;

    assert_eq!(loaded.exit_code, 0, "{loaded:?}");
    assert!(
        loaded
            .stdout
            .lines()
            .any(|line| line == "loaded ux: 44 leaves, 6 assets, 8 users"),
        "{loaded:?}"
    );
    assert_eq!(check.exit_code, 0, "{check:?}");
    assert!(check.stdout.contains("indexes are current"), "{check:?}");
}

#[laravel::test]
async fn ac_fixt_10_a_second_load_is_refused_and_changes_nothing() {
    let app = empty_ux_app().await;
    let first = app
        .bin("starter")
        .args(&["oxleaf:fixture:load", "ux"])
        .run()
        .await;
    assert_eq!(first.exit_code, 0, "{first:?}");

    let again = app
        .bin("starter")
        .args(&["oxleaf:fixture:load", "ux"])
        .run()
        .await;

    assert_eq!(again.exit_code, 11, "{again:?}");
    assert!(
        again.stderr.contains("the database is not empty"),
        "{again:?}"
    );
    let ada = oxleaf::action::Principal::admin(
        oxleaf::id::UserId::from_uuid(fixture_id("user.ada")).expect("never nil"),
    );
    let audit = app
        .as_principal(ada)
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    assert_eq!(
        audit["items"].as_array().map(Vec::len),
        Some(10),
        "{audit:#}"
    );
    assert_eq!(audit["total"], 10, "{audit:#}");
}

#[laravel::test]
async fn ac_fixt_11_an_unknown_seed_and_a_command_without_test_mode_are_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let unknown = app
        .bin("starter")
        .args(&["oxleaf:fixture:load", "nope"])
        .run()
        .await;
    // Without test mode the binary boots with the starter kit's own registration, whose sites need
    // their origins.
    let off = app
        .bin("starter")
        .args(&["oxleaf:fixture:ids"])
        .unset("OXLEAF_TEST_MODE")
        .env("OXLEAF_SITE_EN_URL", "http://localhost:8000")
        .env("OXLEAF_SITE_NL_URL", "http://localhost:8000")
        .run()
        .await;

    assert_eq!(unknown.exit_code, 2, "{unknown:?}");
    assert_eq!(off.exit_code, 13, "{off:?}");
}

#[laravel::test]
async fn ac_fixt_12_the_committed_id_map_is_the_seeds_and_has_every_name_pattern() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let check = app
        .bin("starter")
        .args(&[
            "oxleaf:fixture:ids",
            "--check",
            "tests/e2e/fixture-ids.json",
        ])
        .run()
        .await;

    assert_eq!(check.exit_code, 0, "{check:?}");
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/e2e/fixture-ids.json");
    let map: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("the committed map"))
            .expect("a JSON object of strings");
    for name in [
        "leaf.about",
        "asset.heroMountains",
        "user.paula",
        "token.contentAgent",
        "uid.aboutQuote",
        "redirect.aboutUs",
        "redirect.oldContact",
        "revision.services.demo-en.3",
    ] {
        assert_eq!(map.get(name), Some(&fixture_id(name).to_string()), "{name}");
    }
    for pattern in ["leaf.", "asset.", "user.", "uid.", "revision."] {
        assert!(
            map.keys().any(|name| name.starts_with(pattern)),
            "no name {pattern}*"
        );
    }
    assert_eq!(
        map.keys().filter(|name| name.starts_with("leaf.")).count(),
        44
    );
    assert_eq!(
        map.keys().filter(|name| name.starts_with("asset.")).count(),
        6
    );
    assert_eq!(
        map.keys().filter(|name| name.starts_with("user.")).count(),
        8
    );
}

#[laravel::test]
async fn ac_fixt_27_the_bench_10k_seed_has_its_final_counts() {
    let app = TestApp::fixture(Fixture::Bench10k).await;

    let stats = app.storage().stats().await.expect("stats");
    let root = read_as_ada(
        &app,
        "tree_list",
        json!({ "site": "demo-en", "parent": fixture_id("leaf.bench.root") }),
    )
    .await;
    let cat07 = read_as_ada(
        &app,
        "leaf_list",
        json!({
            "site": "demo-en", "panel": "news",
            "filters": { "category": fixture_id("leaf.bench.cat07") }, "per_page": 1,
        }),
    )
    .await;
    let mut changed = std::collections::BTreeSet::new();
    let mut page = 1;
    loop {
        let rows = read_as_ada(
            &app,
            "leaf_list",
            json!({
                "site": "demo-en", "panel": "news", "status": "changed",
                "page": page, "per_page": 100,
            }),
        )
        .await;
        let items = item_leaves(&rows);
        if items.is_empty() {
            break;
        }
        changed.extend(
            items
                .into_iter()
                .map(|leaf| leaf.as_str().map(str::to_owned)),
        );
        page += 1;
    }

    assert_eq!(stats.leaves, 10_044);
    assert_eq!(stats.leaves_in_trash, 1);
    assert_eq!(root["total"], 9, "{root:#}");
    assert_eq!(item_leaves(&root).len(), 9, "{root:#}");
    assert_eq!(cat07["total"], 449, "{cat07:#}");
    let generated: std::collections::BTreeSet<Option<String>> = (1..=8980)
        .filter(|i| i % 10 == 0)
        .map(|i| Some(fixture_id(&format!("leaf.bench.article{i:05}")).to_string()))
        .collect();
    assert_eq!(generated.len(), 898);
    let changed_generated: std::collections::BTreeSet<Option<String>> =
        changed.intersection(&generated).cloned().collect();
    assert_eq!(changed_generated, generated);
    // Beside them only the UX fixture's own changed article.
    assert_eq!(changed.len(), 899);
    assert!(changed.contains(&Some(fixture_id("leaf.helloOxleaf").to_string())));
}

/// What AC-FIXT-28 compares, read on one app: `leaf_get` of three generated leaves on `demo-en`
/// and `storage().stats()` without `backend` and `database_bytes`.
async fn bench_parity_reads(app: &TestApp) -> Vec<Value> {
    let mut reads = Vec::new();
    for name in [
        "leaf.bench.article00001",
        "leaf.bench.article08980",
        "leaf.bench.root",
    ] {
        reads.push(
            read_as_ada(
                app,
                "leaf_get",
                json!({ "leaf": fixture_id(name), "site": "demo-en" }),
            )
            .await,
        );
    }
    let stats = app.storage().stats().await.expect("stats");
    let stats = oxleaf::storage::StorageStats {
        backend: oxleaf::storage::Backend::Sqlite,
        database_bytes: None,
        ..stats
    };
    reads.push(json!(format!("{stats:?}")));
    reads
}

#[laravel::test]
async fn ac_fixt_28_the_bench_10k_seed_reads_the_same_on_sqlite_and_on_postgres() {
    // The comparison needs both databases at once; the Postgres run is the one in which the
    // harness's cluster is sure to run.
    oxleaf::testing::skip_unless_db!(oxleaf::testing::Db::Postgres);
    let sqlite = TestApp::builder()
        .fixture(Fixture::Bench10k)
        .db(oxleaf::testing::Db::Sqlite)
        .build()
        .await;
    let postgres = TestApp::builder()
        .fixture(Fixture::Bench10k)
        .db(oxleaf::testing::Db::Postgres)
        .build()
        .await;

    let on_sqlite = bench_parity_reads(&sqlite).await;
    let on_postgres = bench_parity_reads(&postgres).await;

    assert_eq!(on_sqlite, on_postgres);
    assert_eq!(
        on_sqlite[0]["fields"]["published_at"], "2026-11-30T00:00:00Z",
        "{:#}",
        on_sqlite[0]
    );
}

#[laravel::test]
async fn ac_fixt_32_the_ux_fixture_with_following_differs_only_in_its_registration() {
    let following = crate::follow::ux_following().await;
    let plain = TestApp::fixture(Fixture::Ux).await;

    let registry = following.resolve::<oxleaf::site::SiteRegistry>();
    assert_eq!(
        registry.site("demo-nl").expect("demo-nl").follows(),
        Some("demo-en")
    );
    let registry = plain.resolve::<oxleaf::site::SiteRegistry>();
    assert_eq!(registry.site("demo-nl").expect("demo-nl").follows(), None);

    for site in ["demo-en", "demo-nl"] {
        let read = async |app: &TestApp| {
            app.as_user("ada")
                .read_json(
                    "leaf_get",
                    json!({ "leaf": fixture_id("leaf.about").to_string(), "site": site }),
                )
                .await
                .expect("ada reads About us")
        };
        let with = read(&following).await;
        let without = read(&plain).await;
        for key in ["version", "status", "fields"] {
            assert_eq!(with[key], without[key], "{site}: {key}");
        }
    }
}

#[laravel::test]
async fn ac_fixt_33_the_starter_binary_serves_the_ux_fixture_with_following() {
    let app = TestApp::builder()
        .env("OXLEAF_FIXTURE", "ux-follow")
        .build()
        .await;

    let migrated = app
        .bin("starter")
        .env("OXLEAF_FIXTURE", "ux-follow")
        .args(&["migrate", "--force"])
        .run()
        .await;
    let loaded = app
        .bin("starter")
        .env("OXLEAF_FIXTURE", "ux-follow")
        .args(&["oxleaf:fixture:load", "ux"])
        .run()
        .await;
    let described = app
        .bin("starter")
        .env("OXLEAF_FIXTURE", "ux-follow")
        .args(&["oxleaf:schema:describe", "--as", "ada@oxleaf.test"])
        .run()
        .await;
    let unknown = app
        .bin("starter")
        .env("OXLEAF_FIXTURE", "nope")
        .args(&["oxleaf:schema:describe"])
        .run()
        .await;

    assert_eq!(migrated.exit_code, 0, "{migrated:?}");
    assert_eq!(loaded.exit_code, 0, "{loaded:?}");
    assert!(
        loaded
            .stdout
            .lines()
            .any(|line| line == "loaded ux: 44 leaves, 6 assets, 8 users"),
        "{loaded:?}"
    );
    assert_eq!(described.exit_code, 0, "{described:?}");
    let view: Value = serde_json::from_str(&described.stdout).expect("the description as JSON");
    let nl = view["site_groups"]
        .as_array()
        .expect("site_groups")
        .iter()
        .flat_map(|group| group["sites"].as_array().expect("sites").clone())
        .find(|site| site["handle"] == "demo-nl")
        .expect("the site demo-nl");
    assert_eq!(nl["follows"], "demo-en", "{nl:#}");
    assert_ne!(unknown.exit_code, 0, "{unknown:?}");
    assert!(
        unknown
            .stderr
            .lines()
            .any(|line| line.contains("OXLEAF_FIXTURE")
                && line.contains(r#"unknown fixture "nope""#)),
        "{unknown:?}"
    );
}

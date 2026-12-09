//! The content of the UX fixture, loaded through the seed writer.
//!
//! The seed holds all 44 leaves in the tree, their localizations, working drafts and live versions,
//! the schedules of `leaf.spring` (`demo-en`, with its scheduled snapshot) and `leaf.winterSale`
//! (`demo-en`), every revision of the fixture's history and
//! the default revisions, and `leaf.oldPromo` in the trash at the storage level. It provisions the
//! eight users through `oxleaf::auth::provision`, appends the ten audit entries through
//! `AuditLog::append`, each written at its own time (their targets name the asset by its fixture id
//! before the asset exists), and provisions `token.contentAgent` through
//! `oxleaf::auth::provision::token` at the time of its audit entry; from then on the stamps and the
//! audit actor by the content agent take its names from the token store. The library's folders and
//! five assets go in through `oxleaf::asset::import`, and the two schedules through the schedule
//! store, and the two redirects of `demo-en` through the redirect store. The two trash items go in
//! through the trash store: `leaf.oldPromo` with the leaves, and `asset.oldBanner`, imported at its
//! own upload time once its folder exists and then moved to the trash with its objects.
//!
//! The writes follow the history the fixture describes, oldest first, with the app clock at each
//! recorded time; the clock ends at `FIXTURE_NOW`. The users come before the leaves they wrote, so
//! every stamp takes its name from `oxleaf_users`; the names are the ones the leaves part stored
//! before.
//!
//! | Time | Who | What |
//! |---|---|---|
//! | 2026-11-10 08:00 | | every user but `ivy`, and the stored last used sites of `ada`, `tess` and `nora` |
//! | 2026-11-10 09:00 | `ada`, CLI | every localization without a later history, in tree order (a leaf on the first of those sites, then the others) |
//! | 2026-11-10 09:05 | `ada`, CLI | the publish of each of them that has a live version; the scheduled unpublish of `leaf.winterSale` (`demo-en`) |
//! | 2026-11-10 09:10 | `ada`, CLI | the save of `leaf.about` (`demo-nl`): its quote |
//! | 2026-11-12 10:00 | `paula`, Admin | `leaf.oldPromo` to the trash |
//! | 2026-11-15 10:00 | | the automatic redirect `/about-us` to `leaf.about` (301, `demo-en`) |
//! | 2026-11-16 10:00 | | the manual redirect `/old-contact` to the URL `/contact` (301, `demo-en`) |
//! | 2026-11-20 to 11-29 | as the history has it | `leaf.services`, `leaf.helloOxleaf` and `leaf.spring` on `demo-en`, each change with its audit entry (entries 1 to 4 and 7 to 9) |
//! | 2026-11-25 10:00 | `ada`, Admin | the audit entry of the upload of `asset.heroMountains` (entry 5); the folders `images`, `images/team`, `documents` and `archive`, and the five assets of the library, from the files under `tests/fixtures/ux/assets/` |
//! | 2026-11-02 10:00, 2026-11-20 10:00 | `ada` | `asset.oldBanner` (`images/old-banner.jpg`), uploaded and then moved to the trash, written after the folders so that it changes none of them |
//! | 2026-11-26 12:00 | `paula`, Admin | the audit entry of the creation of `token.contentAgent` (entry 6), and the token: view and edit on `demo-en` and `demo-nl`, expires 2026-12-26 12:00, last used 2026-11-27 07:15 |
//! | 2026-11-30 16:00 | | `ivy`, invited, and her invitation (expires 2026-12-07 16:00), with the audit entry of `ada`'s invitation through the CLI (entry 10) |

use serde_json::{Value, json};

use super::{FIXTURE_AGENT_TOKEN, FIXTURE_IVY_INVITATION_TOKEN, leaves};
use crate::action::Source;
use crate::testing::SeedUser;
use crate::testing::seed::{By, SeedWriter};

const ADA: By = By::User("user.ada");
const PAULA: By = By::User("user.paula");
const EDDIE: By = By::User("user.eddie");
const CONTENT_AGENT: By = By::Token("token.contentAgent");

/// One leaf of the first day: its content type, its parent (`None`: the root that fits the
/// content type) and its localizations of that day as (site, slug, fields, published).
struct FirstDay {
    name: String,
    content_type: &'static str,
    parent: Option<&'static str>,
    sites: Vec<(&'static str, String, serde_json::Value, bool)>,
}

impl FirstDay {
    fn new(name: &str, content_type: &'static str, parent: Option<&'static str>) -> Self {
        Self {
            name: name.to_owned(),
            content_type,
            parent,
            sites: Vec::new(),
        }
    }

    fn site(mut self, site: &'static str, slug: &str, fields: serde_json::Value) -> Self {
        self.sites.push((site, slug.to_owned(), fields, true));
        self
    }

    /// A localization without a live version.
    fn draft(mut self, site: &'static str, slug: &str, fields: serde_json::Value) -> Self {
        self.sites.push((site, slug.to_owned(), fields, false));
        self
    }
}

/// The leaves in tree order, each with what it got on 2026-11-10.
fn first_day() -> Vec<FirstDay> {
    let mut leaves = vec![
        FirstDay::new("leaf.home", "page", None)
            .site("demo-en", "", leaves::page("Home"))
            .site("demo-nl", "", leaves::page("Home")),
        FirstDay::new("leaf.about", "page", Some("leaf.home"))
            .site("demo-en", "about", leaves::about("demo-en", false))
            .site("demo-nl", "over-ons", leaves::about("demo-nl", false)),
        FirstDay::new("leaf.team", "page", Some("leaf.about")).site(
            "demo-en",
            "team",
            leaves::page("Team"),
        ),
        // `demo-en` comes on 2026-11-20.
        FirstDay::new("leaf.services", "page", Some("leaf.home")).site(
            "demo-nl",
            "diensten",
            leaves::services_nl(),
        ),
        FirstDay::new("leaf.contact", "page", Some("leaf.home"))
            .draft("demo-en", "contact", leaves::page("Contact"))
            .draft("demo-nl", "contact", leaves::page("Contact")),
        // `demo-en` comes on 2026-11-29.
        FirstDay::new("leaf.spring", "page", Some("leaf.home")).draft(
            "demo-nl",
            "lente-actie",
            leaves::page("Lenteactie"),
        ),
        FirstDay::new("leaf.longPage", "page", Some("leaf.home")).site(
            "demo-en",
            "long-page",
            leaves::long_page(),
        ),
        FirstDay::new("leaf.news", "page", Some("leaf.home"))
            .site("demo-en", "news", leaves::page("News"))
            .site("demo-nl", "nieuws", leaves::page("Nieuws")),
        // `demo-en` comes on 2026-11-21.
        FirstDay::new("leaf.helloOxleaf", "article", Some("leaf.news")).site(
            "demo-nl",
            "hallo-oxleaf",
            leaves::hello_nl(),
        ),
        FirstDay::new("leaf.releaseNotes", "article", Some("leaf.news")).draft(
            "demo-en",
            "release-notes-0-1",
            leaves::release_notes(),
        ),
        FirstDay::new("leaf.winterSale", "article", Some("leaf.news"))
            .site("demo-en", "winter-sale", leaves::winter_sale("demo-en"))
            .site("demo-nl", "winteractie", leaves::winter_sale("demo-nl")),
    ];
    for n in 1..=22 {
        leaves.push(
            FirstDay::new(
                &format!("leaf.generated{n:02}"),
                "article",
                Some("leaf.news"),
            )
            .site(
                "demo-en",
                &format!("generated-article-{n:02}"),
                leaves::generated(n),
            ),
        );
    }
    leaves.extend([
        FirstDay::new("leaf.oldPromo", "article", Some("leaf.news")).site(
            "demo-en",
            "old-promo",
            leaves::old_promo(),
        ),
        FirstDay::new("leaf.categories", "page", Some("leaf.home"))
            .site("demo-en", "categories", leaves::page("Categories"))
            .site("demo-nl", "categorieen", leaves::page("Categorieën")),
        FirstDay::new("leaf.catProduct", "category", Some("leaf.categories"))
            .site("demo-en", "product", leaves::category("Product"))
            .site("demo-nl", "product", leaves::category("Product")),
        FirstDay::new("leaf.catEngineering", "category", Some("leaf.categories"))
            .site("demo-en", "engineering", leaves::category("Engineering"))
            .site("demo-nl", "techniek", leaves::category("Techniek")),
        FirstDay::new("leaf.catCommunity", "category", Some("leaf.categories")).site(
            "demo-en",
            "community",
            leaves::category("Community"),
        ),
        FirstDay::new("leaf.mainMenu", "menu", None)
            .site("demo-en", "main-menu", leaves::main_menu("demo-en"))
            .site("demo-nl", "main-menu", leaves::main_menu("demo-nl")),
        FirstDay::new("leaf.settings", "settings", None)
            .site("demo-en", "settings", leaves::settings("demo-en"))
            .site("demo-nl", "settings", leaves::settings("demo-nl")),
        FirstDay::new("leaf.bHome", "page", None).site(
            "brand-b-en",
            "",
            leaves::page("Brand B home"),
        ),
        FirstDay::new("leaf.bAbout", "page", Some("leaf.bHome")).site(
            "brand-b-en",
            "about",
            leaves::page("About Brand B"),
        ),
        FirstDay::new("leaf.bNews", "page", Some("leaf.bHome")).site(
            "brand-b-en",
            "news",
            leaves::page("News"),
        ),
        FirstDay::new("leaf.bSettings", "settings", None).site(
            "brand-b-en",
            "settings",
            leaves::brand_b_settings(),
        ),
    ]);
    leaves
}

/// The 44 leaves of the seed in tree order: the leaves of the UX fixture, `leaf.generated01` to
/// `leaf.generated22` included.
pub(super) fn leaf_names() -> Vec<String> {
    first_day().into_iter().map(|leaf| leaf.name).collect()
}

/// The localizations of the first day with the number of revisions each got that day: 1
/// ("created"), and 2 for one that was published.
pub(super) fn first_day_revisions() -> Vec<(String, &'static str, u32)> {
    first_day()
        .into_iter()
        .flat_map(|leaf| {
            let name = leaf.name;
            leaf.sites
                .into_iter()
                .map(move |(site, _, _, published)| (name.clone(), site, 1 + u32::from(published)))
        })
        .collect()
}

/// One user of the UX fixture: symbolic name, the user, status, last sign-in.
type FixtureUser = (&'static str, SeedUser, &'static str, Option<&'static str>);

/// The users of the UX fixture in its order, with the statuses and last sign-ins of completion
/// 11. Every assignment is to all panels except `nora`'s, which is limited to News.
fn users() -> Vec<FixtureUser> {
    let user = |name, email, admin_language, assignments| SeedUser {
        name,
        email,
        admin_language,
        assignments,
    };
    let signed_in = Some("2026-11-30T09:00:00Z");
    vec![
        (
            "user.ada",
            user(
                "Ada Admin",
                "ada@oxleaf.test",
                "en",
                vec![
                    ("administrator", "demo", None),
                    ("administrator", "brand-b", None),
                ],
            ),
            "active",
            signed_in,
        ),
        (
            "user.paula",
            user(
                "Paula Publisher",
                "paula@oxleaf.test",
                "en",
                vec![("publisher", "demo", None)],
            ),
            "active",
            signed_in,
        ),
        (
            "user.eddie",
            user(
                "Eddie Editor",
                "eddie@oxleaf.test",
                "en",
                vec![("editor", "demo", None)],
            ),
            "active",
            signed_in,
        ),
        (
            "user.tess",
            user(
                "Tess Translator",
                "tess@oxleaf.test",
                "nl",
                vec![("translator", "demo-nl", None), ("viewer", "demo-en", None)],
            ),
            "active",
            signed_in,
        ),
        (
            "user.bob",
            user(
                "Bob Brand",
                "bob@oxleaf.test",
                "en",
                vec![("publisher", "brand-b", None)],
            ),
            "active",
            signed_in,
        ),
        (
            "user.ivy",
            user(
                "Ivy Invited",
                "ivy@oxleaf.test",
                "en",
                vec![("editor", "demo", None)],
            ),
            "invited",
            None,
        ),
        (
            "user.dirk",
            user(
                "Dirk Deactivated",
                "dirk@oxleaf.test",
                "en",
                vec![("editor", "demo", None)],
            ),
            "deactivated",
            Some("2026-11-01T09:00:00Z"),
        ),
        (
            "user.nora",
            user(
                "Nora News",
                "nora@oxleaf.test",
                "en",
                vec![("editor", "demo", Some(vec!["news"]))],
            ),
            "active",
            signed_in,
        ),
    ]
}

/// The stored last used sites of the UX fixture; the other users have none.
const LAST_SITES: [(&str, &str); 3] = [
    ("user.ada", "demo-en"),
    ("user.tess", "demo-nl"),
    ("user.nora", "demo-en"),
];

/// The audit entry of a leaf change on `demo-en`: the leaf's title there is its label, and the
/// entry carries the site and its group.
#[allow(
    clippy::too_many_arguments,
    reason = "every member of the entry is given"
)]
fn leaf_entry(
    at: &str,
    actor: &str,
    source: &str,
    code: &str,
    action: &str,
    leaf: &str,
    label: &str,
    details: Value,
) -> Value {
    json!({
        "at": at, "actor": actor, "source": source, "code": code, "action": action,
        "target": { "kind": "leaf", "id": leaf, "label": label },
        "site": "demo-en", "site_group": "demo",
        "details": details,
    })
}

/// The details of a `PublishLeaf` of a localization that had no live version.
fn first_publish(revision: u32) -> Value {
    json!({
        "revision": revision,
        "previous_live_revision": null,
        "redirects_created": 0,
        "superseded_schedule": false,
    })
}

/// The details of an `UpdateLeaf` of one field of a localization that has no other site's draft to
/// sync.
fn update(field: &str, revision: u32) -> Value {
    json!({
        "changed_fields": [field],
        "slug_changed": false,
        "revision": revision,
        "previous_revision": revision - 1,
        "synced_sites": [],
    })
}

/// The ten audit entries of the UX fixture, oldest first, with the action names and details their
/// actions write, consistent with the fixture's revisions, asset, token and invitation.
pub(crate) fn audit_entries() -> [Value; 10] {
    [
        // 1. `ada` creates Services on English (revision 1 under Home).
        leaf_entry(
            "2026-11-20T09:00:00Z",
            "user.ada",
            "admin",
            "created",
            "CreateLeaf",
            "leaf.services",
            "Services",
            json!({ "content_type": "page", "parent": "@id:leaf.home", "revision": 1 }),
        ),
        // 2. `paula` publishes it: revision 2 becomes the live version.
        leaf_entry(
            "2026-11-20T09:30:00Z",
            "user.paula",
            "admin",
            "published",
            "PublishLeaf",
            "leaf.services",
            "Services",
            first_publish(2),
        ),
        // 3. `ada` creates Hello Oxleaf on English (revision 1 under News).
        leaf_entry(
            "2026-11-21T08:00:00Z",
            "user.ada",
            "admin",
            "created",
            "CreateLeaf",
            "leaf.helloOxleaf",
            "Hello Oxleaf",
            json!({ "content_type": "article", "parent": "@id:leaf.news", "revision": 1 }),
        ),
        // 4. `paula` publishes it.
        leaf_entry(
            "2026-11-21T08:30:00Z",
            "user.paula",
            "admin",
            "published",
            "PublishLeaf",
            "leaf.helloOxleaf",
            "Hello Oxleaf",
            first_publish(2),
        ),
        // 5. `ada` uploads hero-mountains.jpg to `images` (421,888 bytes).
        json!({
            "at": "2026-11-25T10:00:00Z", "actor": "user.ada", "source": "admin",
            "code": "asset_uploaded", "action": "CreateAsset",
            "target": { "kind": "asset", "id": "asset.heroMountains", "label": "hero-mountains.jpg" },
            "details": { "folder": "images", "size": 421_888, "file_type": "jpeg" },
        }),
        // 6. `paula` creates the content agent: view and edit on both Demo sites, 30 days.
        json!({
            "at": "2026-11-26T12:00:00Z", "actor": "user.paula", "source": "admin",
            "code": "token_created", "action": "CreateToken",
            "target": { "kind": "token", "id": "token.contentAgent", "label": "Content agent" },
            "details": {
                "scopes": { "demo-en": ["view", "edit"], "demo-nl": ["view", "edit"] },
                "expires_at": "2026-12-26T12:00:00Z",
            },
        }),
        // 7. The content agent changes the summary of Hello Oxleaf through MCP (revision 3).
        leaf_entry(
            "2026-11-27T07:15:00Z",
            "token.contentAgent",
            "mcp",
            "updated",
            "UpdateLeaf",
            "leaf.helloOxleaf",
            "Hello Oxleaf",
            update("summary", 3),
        ),
        // 8. `eddie` changes the blocks of Services (revision 3).
        leaf_entry(
            "2026-11-28T14:00:00Z",
            "user.eddie",
            "admin",
            "updated",
            "UpdateLeaf",
            "leaf.services",
            "Services",
            update("blocks", 3),
        ),
        // 9. `paula` schedules the publish of Spring campaign (revision 2).
        leaf_entry(
            "2026-11-29T09:00:00Z",
            "user.paula",
            "admin",
            "scheduled_publish",
            "ScheduleLeaf",
            "leaf.spring",
            "Spring campaign",
            json!({ "publish_at": "2026-12-08T09:00:00Z", "unpublish_at": null, "revision": 2 }),
        ),
        // 10. `ada` invites `ivy` through the CLI as Editor of Oxleaf Demo, all panels.
        json!({
            "at": "2026-11-30T16:00:00Z", "actor": "user.ada", "source": "cli",
            "code": "user_invited", "action": "InviteUser",
            "target": { "kind": "user", "id": "user.ivy", "label": "Ivy Invited" },
            "details": {
                "email": "ivy@oxleaf.test",
                "assignments": [
                    { "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }
                ],
            },
        }),
    ]
}

/// Loads the UX seed's parts into an app with the UX registration and no content.
pub(crate) async fn load(seed: &mut SeedWriter<'_>) {
    // Every user was created at 2026-11-10T08:00:00Z, `ivy` later.
    let mut users = users();
    let ivy = users.remove(5);
    seed.at("2026-11-10T08:00:00Z");
    for (name, user, status, last_sign_in_at) in users {
        seed.user(name, user, status, last_sign_in_at).await;
    }
    for (user, site) in LAST_SITES {
        seed.ui_state(user, site).await;
    }

    // 2026-11-10: `ada` through the CLI. Sibling order is the order of the `leaf` calls under one
    // parent.
    let leaves = first_day();
    seed.source(Source::Cli).at("2026-11-10T09:00:00Z");
    for leaf in &leaves {
        let mut sites = leaf.sites.iter();
        let Some((site, slug, fields, _)) = sites.next() else {
            continue;
        };
        seed.leaf(
            &leaf.name,
            leaf.content_type,
            leaf.parent,
            site,
            slug,
            fields.clone(),
            ADA,
        )
        .await;
        for (site, slug, fields, _) in sites {
            seed.localize(&leaf.name, site, slug, fields.clone(), ADA)
                .await;
        }
    }
    seed.at("2026-11-10T09:05:00Z");
    for leaf in &leaves {
        for (site, _, _, published) in &leaf.sites {
            if *published {
                seed.publish(&leaf.name, site, ADA).await;
            }
        }
    }
    // `ada` schedules the unpublish of the winter sale, without a snapshot.
    seed.schedule(
        "leaf.winterSale",
        "demo-en",
        None,
        Some("2026-12-31T23:00:00Z"),
        ADA,
        false,
    )
    .await;
    seed.at("2026-11-10T09:10:00Z");
    seed.save(
        "leaf.about",
        "demo-nl",
        serde_json::json!({ "blocks": leaves::about("demo-nl", true)["blocks"] }),
        ADA,
    )
    .await;

    // `leaf.oldPromo`, published, to the trash.
    seed.source(Source::Admin).at("2026-11-12T10:00:00Z");
    seed.trash_leaf("leaf.oldPromo", PAULA).await;

    // The two redirects of `demo-en`.
    seed.at("2026-11-15T10:00:00Z");
    seed.redirect(
        "redirect.aboutUs",
        "demo-en",
        "/about-us",
        json!({ "leaf": "@id:leaf.about" }),
        301,
        "automatic",
    )
    .await;
    seed.at("2026-11-16T10:00:00Z");
    seed.redirect(
        "redirect.oldContact",
        "demo-en",
        "/old-contact",
        json!({ "url": "/contact" }),
        301,
        "manual",
    )
    .await;

    // The history, with its audit entries (each moves the clock to its own time).
    let [e1, e2, e3, e4, e5, e6, e7, e8, e9, e10] = audit_entries();
    seed.at("2026-11-20T09:00:00Z");
    seed.localize(
        "leaf.services",
        "demo-en",
        "services",
        leaves::services_en(),
        ADA,
    )
    .await;
    seed.audit(e1).await;
    seed.at("2026-11-20T09:30:00Z");
    seed.publish("leaf.services", "demo-en", PAULA).await;
    seed.audit(e2).await;

    seed.at("2026-11-21T08:00:00Z");
    seed.localize(
        "leaf.helloOxleaf",
        "demo-en",
        "hello-oxleaf",
        leaves::hello_en(),
        ADA,
    )
    .await;
    seed.audit(e3).await;
    seed.at("2026-11-21T08:30:00Z");
    seed.publish("leaf.helloOxleaf", "demo-en", PAULA).await;
    seed.audit(e4).await;

    // The upload of `asset.heroMountains` (entry 5), and the library: the four folders and the five
    // assets `ada` uploaded at that time.
    seed.audit(e5).await;
    library(seed).await;
    // `paula` creates the content agent (entry 6), 30 days; its last use is the update of
    // 2026-11-27T07:15:00Z below.
    seed.audit(e6).await;
    seed.token(
        "token.contentAgent",
        "user.paula",
        "Content agent",
        FIXTURE_AGENT_TOKEN,
        json!({ "demo-en": ["view", "edit"], "demo-nl": ["view", "edit"] }),
        "2026-12-26T12:00:00Z",
        Some("2026-11-27T07:15:00Z"),
    )
    .await;

    seed.source(Source::Mcp).at("2026-11-27T07:15:00Z");
    seed.save(
        "leaf.helloOxleaf",
        "demo-en",
        leaves::hello_en_update(),
        CONTENT_AGENT,
    )
    .await;
    seed.audit(e7).await;

    seed.source(Source::Admin).at("2026-11-28T14:00:00Z");
    seed.save(
        "leaf.services",
        "demo-en",
        leaves::services_en_update(),
        EDDIE,
    )
    .await;
    seed.audit(e8).await;

    // The scheduled publish of `leaf.spring` (`demo-en`), revision 2.
    seed.at("2026-11-29T08:45:00Z");
    seed.localize(
        "leaf.spring",
        "demo-en",
        "spring-campaign",
        leaves::page("Spring campaign"),
        PAULA,
    )
    .await;
    seed.at("2026-11-29T09:00:00Z");
    seed.schedule(
        "leaf.spring",
        "demo-en",
        Some("2026-12-08T09:00:00Z"),
        None,
        PAULA,
        true,
    )
    .await;
    seed.audit(e9).await;

    // `ivy`'s invitation, sent 2026-11-30T16:00:00Z, expires 2026-12-07T16:00:00Z.
    let (name, user, status, last_sign_in_at) = ivy;
    seed.at("2026-11-30T16:00:00Z");
    seed.user(name, user, status, last_sign_in_at).await;
    seed.invitation(name, FIXTURE_IVY_INVITATION_TOKEN, "2026-12-07T16:00:00Z")
        .await;
    seed.audit(e10).await;

    seed.at(crate::clock::FIXTURE_NOW);
}

/// The directory of the UX fixture's asset files, in this crate's source tree.
pub(crate) fn assets_directory() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ux/assets")
}

/// The library of the fixture: the folders `images`, `images/team`, `documents` and `archive`, and
/// the five assets with their focal points and alt texts, uploaded by `ada` at 2026-11-25T10:00:00Z
/// with an empty credit; then `asset.oldBanner` in the trash.
async fn library(seed: &mut SeedWriter<'_>) {
    let root = assets_directory();
    let read = |path: &str| -> Vec<u8> {
        if !seed_writes(seed) {
            return Vec::new();
        }
        std::fs::read(root.join(path)).unwrap_or_else(|_| {
            panic!("ux fixture assets not found at {}", root.display());
        })
    };
    let hero = read("images/hero-mountains.jpg");
    let ada = read("images/team/ada.jpg");
    let office = read("images/office.png");
    let banner = read("images/unused-banner.webp");
    let price_list = read("documents/price-list.pdf");
    let old_banner = read("images/old-banner.jpg");

    seed.at("2026-11-25T10:00:00Z");
    for folder in ["images", "images/team", "documents", "archive"] {
        seed.folder(folder).await;
    }
    seed.asset(
        "asset.heroMountains",
        "images/hero-mountains.jpg",
        &hero,
        (50, 40),
        &[
            ("demo-en", "Snowy mountains at sunrise"),
            ("demo-nl", "Besneeuwde bergen bij zonsopgang"),
            ("brand-b-en", "Snowy mountains at sunrise"),
        ],
        ADA,
    )
    .await;
    seed.asset(
        "asset.teamAda",
        "images/team/ada.jpg",
        &ada,
        (50, 30),
        &[("demo-en", "Portrait of Ada")],
        ADA,
    )
    .await;
    seed.asset(
        "asset.office",
        "images/office.png",
        &office,
        (50, 50),
        &[],
        ADA,
    )
    .await;
    seed.asset(
        "asset.unusedBanner",
        "images/unused-banner.webp",
        &banner,
        (50, 50),
        &[("demo-en", "Banner"), ("demo-nl", "Banner")],
        ADA,
    )
    .await;
    seed.asset(
        "asset.priceList",
        "documents/price-list.pdf",
        &price_list,
        (50, 50),
        &[],
        ADA,
    )
    .await;

    // The asset in the trash, at its own times; the clock returns to the library's time.
    seed.at("2026-11-02T10:00:00Z");
    seed.asset(
        "asset.oldBanner",
        "images/old-banner.jpg",
        &old_banner,
        (50, 50),
        &[("demo-en", "Old banner")],
        ADA,
    )
    .await;
    seed.at("2026-11-20T10:00:00Z");
    seed.trash_asset("asset.oldBanner", ADA).await;
    seed.at("2026-11-25T10:00:00Z");
}

/// Whether the writer writes; a writer that only learns names reads no file.
fn seed_writes(seed: &SeedWriter<'_>) -> bool {
    seed.writes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_are_the_eight_of_admin_ux_4_8_with_ivy_sixth() {
        let users = users();

        assert_eq!(users.len(), 8);
        assert_eq!(users[5].0, "user.ivy");
        assert_eq!(users[5].2, "invited");
        for (name, user, _, _) in &users {
            assert_eq!(*name, user.symbolic_name());
            assert_eq!(
                Some(user.name),
                crate::testing::ux::people::user_name(name),
                "{name}"
            );
        }
    }

    #[test]
    fn the_audit_entries_are_the_ten_of_admin_ux_4_10_oldest_first() {
        let entries = audit_entries();
        let rows: Vec<(&str, &str, &str, &str)> = entries
            .iter()
            .map(|entry| {
                (
                    entry["at"].as_str().expect("at"),
                    entry["actor"].as_str().expect("actor"),
                    entry["source"].as_str().expect("source"),
                    entry["code"].as_str().expect("code"),
                )
            })
            .collect();

        assert_eq!(
            rows,
            [
                ("2026-11-20T09:00:00Z", "user.ada", "admin", "created"),
                ("2026-11-20T09:30:00Z", "user.paula", "admin", "published"),
                ("2026-11-21T08:00:00Z", "user.ada", "admin", "created"),
                ("2026-11-21T08:30:00Z", "user.paula", "admin", "published"),
                (
                    "2026-11-25T10:00:00Z",
                    "user.ada",
                    "admin",
                    "asset_uploaded"
                ),
                (
                    "2026-11-26T12:00:00Z",
                    "user.paula",
                    "admin",
                    "token_created"
                ),
                (
                    "2026-11-27T07:15:00Z",
                    "token.contentAgent",
                    "mcp",
                    "updated"
                ),
                ("2026-11-28T14:00:00Z", "user.eddie", "admin", "updated"),
                (
                    "2026-11-29T09:00:00Z",
                    "user.paula",
                    "admin",
                    "scheduled_publish"
                ),
                ("2026-11-30T16:00:00Z", "user.ada", "cli", "user_invited"),
            ]
        );
        assert_eq!(
            entries[7]["details"],
            json!({
                "changed_fields": ["blocks"],
                "slug_changed": false,
                "revision": 3,
                "previous_revision": 2,
                "synced_sites": [],
            })
        );
    }

    #[test]
    fn the_first_day_holds_44_leaves() {
        let leaves = first_day();

        assert_eq!(leaves.len(), 44);
        let names: std::collections::BTreeSet<&str> =
            leaves.iter().map(|leaf| leaf.name.as_str()).collect();
        assert_eq!(names.len(), 44);
        assert!(leaves.iter().all(|leaf| !leaf.sites.is_empty()));
    }
}

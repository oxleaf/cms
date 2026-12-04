//! The content of the UX fixture (docs/spec/harness.md 7.4; the fixture is
//! docs/spec/admin-ux.md section 4), loaded through the seed writer.
//!
//! The storage slice loads the leaves part of docs/spec/slices.md 3.2: all 44 leaves in the tree
//! of completion 1, their localizations, working drafts and live versions, the scheduled
//! snapshot of `leaf.spring` (`demo-en`), every revision of admin-ux.md 4.5 and the default
//! revisions of completion 9, and `leaf.oldPromo` in the trash at the storage level. The users
//! slice adds the part "Users, the invitation of `ivy`, the stored last used site": the eight
//! users of admin-ux.md 4.8 (completion 11), through `oxleaf::auth::provision`. The audit
//! entries, the token, the assets, the schedule rows, the redirects and the trash items are later
//! parts; asset references are fixture ids without asset rows.
//!
//! The writes follow the history the fixture describes, oldest first, with the app clock at
//! each recorded time; the clock ends at `FIXTURE_NOW` (harness.md 7.1 rule 5). The users come
//! before the leaves they wrote, so every stamp takes its name from `oxleaf_users`; the names are
//! the ones the leaves part stored before.
//!
//! | Time | Who | What |
//! |---|---|---|
//! | 2026-11-10 08:00 | | every user but `ivy`, and the stored last used sites of `ada`, `tess` and `nora` |
//! | 2026-11-10 09:00 | `ada`, CLI | every localization that admin-ux.md 4.5 does not list, in tree order (a leaf on the first of those sites, then the others) |
//! | 2026-11-10 09:05 | `ada`, CLI | the publish of each of them that has a live version |
//! | 2026-11-10 09:10 | `ada`, CLI | the save of `leaf.about` (`demo-nl`): its quote |
//! | 2026-11-12 10:00 | `paula`, Admin | `leaf.oldPromo` to the trash |
//! | 2026-11-20 to 11-29 | as 4.5 | `leaf.services`, `leaf.helloOxleaf` and `leaf.spring` on `demo-en` |
//! | 2026-11-30 16:00 | | `ivy`, invited, and her invitation (expires 2026-12-07 16:00) |

use super::{FIXTURE_IVY_INVITATION_TOKEN, leaves};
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

/// The leaves in tree order (completion 1), each with what it got on 2026-11-10.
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
        // `demo-en` comes on 2026-11-20 (admin-ux.md 4.5).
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

/// One user of admin-ux.md 4.8: symbolic name, the user, status, last sign-in.
type FixtureUser = (&'static str, SeedUser, &'static str, Option<&'static str>);

/// The users of admin-ux.md 4.8 in its order, with the statuses and last sign-ins of completion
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

/// The stored last used sites of admin-ux.md 4.8; the other users have none.
const LAST_SITES: [(&str, &str); 3] = [
    ("user.ada", "demo-en"),
    ("user.tess", "demo-nl"),
    ("user.nora", "demo-en"),
];

/// Loads the UX seed's parts into an app with the UX registration and no content.
pub(crate) async fn load(seed: &mut SeedWriter<'_>) {
    // Completion 11: every user was created at 2026-11-10T08:00:00Z, `ivy` later.
    let mut users = users();
    let ivy = users.remove(5);
    seed.at("2026-11-10T08:00:00Z");
    for (name, user, status, last_sign_in_at) in users {
        seed.user(name, user, status, last_sign_in_at).await;
    }
    for (user, site) in LAST_SITES {
        seed.ui_state(user, site).await;
    }

    // 2026-11-10: `ada` through the CLI (completion 9). Sibling order is the order of the
    // `leaf` calls under one parent.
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
    seed.at("2026-11-10T09:10:00Z");
    seed.save(
        "leaf.about",
        "demo-nl",
        serde_json::json!({ "blocks": leaves::about("demo-nl", true)["blocks"] }),
        ADA,
    )
    .await;

    // admin-ux.md 4.12: `leaf.oldPromo`, published, to the trash.
    seed.source(Source::Admin).at("2026-11-12T10:00:00Z");
    seed.trash_leaf("leaf.oldPromo", PAULA).await;

    // admin-ux.md 4.5.
    seed.at("2026-11-20T09:00:00Z");
    seed.localize(
        "leaf.services",
        "demo-en",
        "services",
        leaves::services_en(),
        ADA,
    )
    .await;
    seed.at("2026-11-20T09:30:00Z");
    seed.publish("leaf.services", "demo-en", PAULA).await;

    seed.at("2026-11-21T08:00:00Z");
    seed.localize(
        "leaf.helloOxleaf",
        "demo-en",
        "hello-oxleaf",
        leaves::hello_en(),
        ADA,
    )
    .await;
    seed.at("2026-11-21T08:30:00Z");
    seed.publish("leaf.helloOxleaf", "demo-en", PAULA).await;

    seed.source(Source::Mcp).at("2026-11-27T07:15:00Z");
    seed.save(
        "leaf.helloOxleaf",
        "demo-en",
        leaves::hello_en_update(),
        CONTENT_AGENT,
    )
    .await;

    seed.source(Source::Admin).at("2026-11-28T14:00:00Z");
    seed.save(
        "leaf.services",
        "demo-en",
        leaves::services_en_update(),
        EDDIE,
    )
    .await;

    // Completion 10: the scheduled publish of `leaf.spring` (`demo-en`), revision 2.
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
    seed.scheduled_snapshot(
        "leaf.spring",
        "demo-en",
        Some("2026-12-08T09:00:00Z"),
        None,
        PAULA,
    )
    .await;

    // admin-ux.md 4.8: `ivy`'s invitation, sent 2026-11-30T16:00:00Z, expires 2026-12-07T16:00:00Z.
    let (name, user, status, last_sign_in_at) = ivy;
    seed.at("2026-11-30T16:00:00Z");
    seed.user(name, user, status, last_sign_in_at).await;
    seed.invitation(name, FIXTURE_IVY_INVITATION_TOKEN, "2026-12-07T16:00:00Z")
        .await;

    seed.at(crate::clock::FIXTURE_NOW);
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
    fn the_first_day_holds_44_leaves() {
        let leaves = first_day();

        assert_eq!(leaves.len(), 44);
        let names: std::collections::BTreeSet<&str> =
            leaves.iter().map(|leaf| leaf.name.as_str()).collect();
        assert_eq!(names.len(), 44);
        assert!(leaves.iter().all(|leaf| !leaf.sites.is_empty()));
    }
}

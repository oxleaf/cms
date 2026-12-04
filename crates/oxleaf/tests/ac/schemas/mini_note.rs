//! The schema `MiniNote` of docs/spec/editorial-access.md "Test schemas", and the variants of its
//! roles that the RBAC ACs name.
//!
//! - Site group `g` ("G") with `g-en` (locale `en`, no prefix) and `g-nl` (locale `nl`, prefix
//!   `/nl`).
//! - Content type `note` (routable; allowed children `note`): `title` text, required, max 20;
//!   `body` text, max 50.
//! - Panel `notes`: a tree panel from `/`.
//! - Roles, in this order: `manager`, `pub-only`, `edit-only` ([`roles`]).
//! - Users (provisioned, active, password `FIXTURE_PASSWORD`): `mia` (Manager on `g`), `pat`
//!   (`pub-only` on `g`), `ed` (`edit-only` on `g`). The spec gives their handles only; their
//!   names and emails are this file's ("Mia Manager", `mia@oxleaf.test`, …).
//! - Content, created by `mia` at `FIXTURE_NOW` through the seed writer ([`content`]):
//!   `note.root` at `/` with the title "Root", published on `g-en`; `note.first` at `/first` with
//!   the title "First", a draft on `g-en`. Neither is enabled on `g-nl`.
//!
//! "Given the schema `MiniNote`" is [`build`]; [`builder`] is the app without its content, for a
//! test that changes the builder first.

use oxleaf::action::Source;
use oxleaf::prelude::*;
use oxleaf::testing::seed::By;
use oxleaf::testing::{FIXTURE_NOW, SeedUser, TestApp, TestAppBuilder};
use serde_json::json;

/// The registration of `MiniNote` and its three users.
pub fn builder() -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .user(mia())
        .user(pat())
        .user(ed())
}

/// "Given the schema `MiniNote`": the app of [`builder`] with its [`content`].
pub async fn build() -> TestApp {
    let app = builder().build().await;
    content(&app).await;
    app
}

/// The content of `MiniNote`, written by `mia` at `FIXTURE_NOW` through the admin.
pub async fn content(app: &TestApp) {
    let mia = By::User("user.mia");
    let mut seed = app.seed();
    seed.source(Source::Admin).at(FIXTURE_NOW);
    seed.leaf(
        "note.root",
        "note",
        None,
        "g-en",
        "",
        json!({ "title": "Root" }),
        mia,
    )
    .await;
    seed.publish("note.root", "g-en", mia).await;
    seed.leaf(
        "note.first",
        "note",
        Some("note.root"),
        "g-en",
        "first",
        json!({ "title": "First" }),
        mia,
    )
    .await;
}

/// `mia`: Manager on `g`.
pub fn mia() -> SeedUser {
    SeedUser {
        name: "Mia Manager",
        email: "mia@oxleaf.test",
        admin_language: "en",
        assignments: vec![("manager", "g", None)],
    }
}

/// `pat`: `pub-only` on `g`.
pub fn pat() -> SeedUser {
    SeedUser {
        name: "Pat Publisher",
        email: "pat@oxleaf.test",
        admin_language: "en",
        assignments: vec![("pub-only", "g", None)],
    }
}

/// `ed`: `edit-only` on `g`.
pub fn ed() -> SeedUser {
    SeedUser {
        name: "Ed Editor",
        email: "ed@oxleaf.test",
        admin_language: "en",
        assignments: vec![("edit-only", "g", None)],
    }
}

/// `note` of `MiniNote`.
#[derive(ContentType)]
#[content_type(children(Note))]
pub struct Note {
    #[field(required, max = 20)]
    pub title: String,
    #[field(max = 50)]
    pub body: String,
}

/// The registration of `MiniNote`.
pub fn configure(ox: &mut Oxleaf) {
    with_roles(ox, roles());
}

/// `MiniNote` with a second role registered under the handle `manager` (AC-RBAC-04).
pub fn configure_with_a_second_manager(ox: &mut Oxleaf) {
    let mut roles = roles();
    roles.push(Role::new("manager"));
    with_roles(ox, roles);
}

/// `MiniNote` with the role `manager` registered as `Role::new("Manager")` (AC-RBAC-05).
pub fn configure_with_the_manager_handle_capitalized(ox: &mut Oxleaf) {
    let mut roles = roles();
    roles[0] = Role::new("Manager")
        .label("en", "Manager")
        .allow([View, Edit, Publish, Delete, Move])
        .capabilities(Capability::ALL);
    with_roles(ox, roles);
}

/// `MiniNote` without the capability `users.manage` in any role (AC-RBAC-05).
pub fn configure_without_users_manage(ox: &mut Oxleaf) {
    let mut roles = roles();
    roles[0] = Role::new("manager")
        .label("en", "Manager")
        .allow([View, Edit, Publish, Delete, Move])
        .capabilities(
            Capability::ALL
                .into_iter()
                .filter(|capability| *capability != Capability::UsersManage),
        );
    with_roles(ox, roles);
}

/// `MiniNote` with the role `manager` declared with `.label("de", "Leiter")` (AC-RBAC-28).
pub fn configure_with_a_german_manager_label(ox: &mut Oxleaf) {
    let mut roles = roles();
    roles[0] = manager().label("de", "Leiter");
    with_roles(ox, roles);
}

/// `MiniNote` without the role `edit-only` (AC-RBAC-29): an app rebuilt with it over the same
/// database keeps `ed`'s stored assignment, which then grants nothing.
pub fn configure_without_edit_only(ox: &mut Oxleaf) {
    let mut roles = roles();
    roles.pop();
    with_roles(ox, roles);
}

/// The roles of `MiniNote`, in registration order.
pub fn roles() -> Vec<Role> {
    vec![
        manager(),
        Role::new("pub-only").allow([View, Edit, Publish]),
        Role::new("edit-only").allow([Edit]),
    ]
}

fn manager() -> Role {
    Role::new("manager")
        .label("en", "Manager")
        .allow([View, Edit, Publish, Delete, Move])
        .capabilities(Capability::ALL)
}

/// The content type, the site group and its panel of `MiniNote`, and the given roles.
fn with_roles(ox: &mut Oxleaf, roles: Vec<Role>) {
    ox.content_type::<Note>();
    ox.site_group("g", |group| {
        group.name("G");
        group.site("g-en", |site| site.locale("en"));
        group.site("g-nl", |site| site.locale("nl").prefix("/nl"));
        group.panels("Content", [Panel::tree("Notes").from("/")]);
    });
    for role in roles {
        ox.role(role);
    }
}

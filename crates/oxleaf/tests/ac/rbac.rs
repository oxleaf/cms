//! RBAC: roles in code, role assignments and permission evaluation
//! (docs/spec/editorial-access.md 12).
//!
//! The tests whose names start with `ac_` are the checks of their ACs; the others check what the
//! ACs of later slices stand on.

use std::sync::Arc;

use oxleaf::ErrorKind;
use oxleaf::action::{ErrorData, Principal, Source};
use oxleaf::auth::provision::{self, ProvisionUser};
use oxleaf::auth::{
    Access, AccessSummary, AdminLanguage, AssignmentInput, Capability, LeafAction, PanelAccess,
    PanelLimit, Roles, Scope, SiteAccess, UserStatus, ViewFilter,
};
use oxleaf::id::{LeafId, TokenId, UserId};
use oxleaf::query::{Load, QuerySpec, ReadScope};
use oxleaf::storage::{StorageRead, Variant};
use oxleaf::testing::{
    BootFailure, FIXTURE_PASSWORD, Fixture, TestApp, fixture_id, framework_execute,
};
use serde_json::json;

use crate::schemas::mini_note;

use LeafAction::{Delete, Edit, Move, Publish, Translate, View};

/// The boot failure of an app with the registration.
async fn boot_failure(configure: fn(&mut oxleaf::Oxleaf)) -> BootFailure {
    TestApp::builder()
        .configure(configure)
        .try_build()
        .await
        .err()
        .expect("the app does not boot")
}

/// The first line of the role errors (boot check 4): Oxleaf's message starts with `oxleaf: `,
/// behind the framework's `booting … failed: `.
const ROLES_INVALID: &str = "oxleaf: the roles are invalid:";

/// The line of the boot message that starts with `text`: the role errors stand one per line.
fn line_with<'a>(failure: &'a BootFailure, text: &str) -> &'a str {
    failure
        .message
        .lines()
        .find(|line| line.starts_with(text))
        .unwrap_or_else(|| panic!("no line starts with {text:?}:\n{}", failure.message))
}

/// The app's permission evaluation.
fn access(app: &TestApp) -> Arc<Access> {
    app.resolve::<Access>()
}

/// The principal of a user the app knows, in the admin.
fn user(app: &TestApp, name: &str) -> Principal {
    app.as_user(name).principal().clone()
}

/// The identifier of a symbolic leaf name.
fn leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("never nil")
}

/// Asserts a `PermissionDenied` error that names the permission and the site.
#[track_caller]
#[allow(
    clippy::result_large_err,
    clippy::needless_pass_by_value,
    reason = "it takes the result of an Access method as it comes"
)]
fn assert_denied(result: Result<(), oxleaf::Error>, permission: &str, site: Option<&str>) {
    let error = result.expect_err("the principal is denied");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let ErrorData::PermissionDenied {
        permission: named,
        site: on,
        ..
    } = &error.data
    else {
        panic!("no permission payload: {error:?}");
    };
    assert_eq!(named.as_deref(), Some(permission), "{error}");
    assert_eq!(on.as_deref(), site, "{error}");
}

/// Asserts a `PermissionDenied` error that names a permission and the site.
#[track_caller]
#[allow(
    clippy::result_large_err,
    reason = "it takes the result of an Access method as it comes"
)]
fn assert_denied_on(result: &Result<(), oxleaf::Error>, site: Option<&str>) {
    let Err(error) = result else {
        panic!("the principal is denied");
    };
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let ErrorData::PermissionDenied {
        permission,
        site: on,
        ..
    } = &error.data
    else {
        panic!("no permission payload: {error:?}");
    };
    assert!(permission.is_some(), "{error}");
    assert_eq!(on.as_deref(), site, "{error}");
}

// --- ACs ---------------------------------------------------------------------------------------

#[laravel::test]
async fn ac_rbac_04_a_second_role_named_manager_stops_the_boot() {
    let failure = boot_failure(mini_note::configure_with_a_second_manager).await;

    assert!(
        failure.message.contains(ROLES_INVALID),
        "{}",
        failure.message
    );
    // The error names the role.
    assert!(
        line_with(&failure, "duplicate role").contains("manager"),
        "{}",
        failure.message
    );
    // Nothing else is wrong with `MiniNote`.
    assert!(
        !failure.message.contains("invalid role handle"),
        "{}",
        failure.message
    );
    assert!(
        !failure.message.contains("no role holds users.manage"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_rbac_05_an_invalid_handle_and_a_missing_users_manage_stop_the_boot() {
    let invalid = boot_failure(mini_note::configure_with_the_manager_handle_capitalized).await;
    let unmanaged = boot_failure(mini_note::configure_without_users_manage).await;

    assert!(
        line_with(&invalid, "invalid role handle").contains("Manager"),
        "{}",
        invalid.message
    );
    // `Manager` still holds `users.manage`.
    assert!(
        !invalid.message.contains("no role holds users.manage"),
        "{}",
        invalid.message
    );

    assert!(
        unmanaged.message.contains("no role holds users.manage"),
        "{}",
        unmanaged.message
    );
    assert!(
        !unmanaged.message.contains("invalid role handle"),
        "{}",
        unmanaged.message
    );
    for failure in [&invalid, &unmanaged] {
        assert!(
            failure.message.contains(ROLES_INVALID),
            "{}",
            failure.message
        );
    }
}

#[laravel::test]
async fn ac_rbac_28_a_label_in_another_language_than_en_or_nl_stops_the_boot() {
    let failure = boot_failure(mini_note::configure_with_a_german_manager_label).await;

    assert!(
        failure.message.contains(ROLES_INVALID),
        "{}",
        failure.message
    );
    let line = line_with(&failure, "unknown admin language");
    assert!(line.contains("manager"), "{}", failure.message);
    assert!(line.contains("de"), "{}", failure.message);
}

#[laravel::test]
async fn ac_rbac_08_a_leaf_action_is_allowed_on_the_sites_an_assignment_covers() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let about = leaf(&app, "leaf.about");
    let (tess, paula) = (user(&app, "tess"), user(&app, "paula"));

    // Tess: Translator on demo-nl, Viewer on demo-en.
    assert_eq!(
        access.leaf(&tess, Translate, about, "demo-nl").await,
        Ok(())
    );
    assert_denied(
        access.leaf(&tess, Translate, about, "demo-en").await,
        "translate",
        Some("demo-en"),
    );
    // Paula: Publisher on the site group demo, which covers both of its sites but not Brand B.
    assert_eq!(access.leaf(&paula, Publish, about, "demo-en").await, Ok(()));
    assert_eq!(access.leaf(&paula, Publish, about, "demo-nl").await, Ok(()));
    assert_denied(
        access.leaf(&paula, Publish, about, "brand-b-en").await,
        "publish",
        Some("brand-b-en"),
    );
}

#[laravel::test]
async fn ac_rbac_11_reference_access_needs_one_site_of_the_group_not_the_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (nora, bob) = (user(&app, "nora"), user(&app, "bob"));

    // Nora's assignment is limited to the News panel, yet she may reference the whole group.
    assert!(access.can_reference(&nora, "demo").await);
    // Bob holds Publisher on Brand B only.
    assert!(!access.can_reference(&bob, "demo").await);
    // A category is outside the News panel: Nora may not view it.
    assert_denied(
        access
            .leaf(&nora, View, leaf(&app, "leaf.catProduct"), "demo-en")
            .await,
        "view",
        Some("demo-en"),
    );
}

#[laravel::test]
async fn ac_rbac_13_a_scoped_capability_is_held_on_the_sites_its_assignment_covers() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (bob, eddie, nora) = (user(&app, "bob"), user(&app, "eddie"), user(&app, "nora"));

    assert_eq!(
        access
            .capability(&bob, Capability::RedirectsManage, Some("brand-b-en"))
            .await,
        Ok(())
    );
    assert_denied(
        access
            .capability(&bob, Capability::RedirectsManage, Some("demo-en"))
            .await,
        "redirects.manage",
        Some("demo-en"),
    );
    assert_eq!(
        access
            .capability(&eddie, Capability::RedirectsView, Some("demo-en"))
            .await,
        Ok(())
    );
    assert_denied(
        access
            .capability(&eddie, Capability::RedirectsManage, Some("demo-en"))
            .await,
        "redirects.manage",
        Some("demo-en"),
    );
    // The panel limit of Nora's assignment does not restrict a capability.
    assert_eq!(
        access
            .capability(&nora, Capability::RedirectsView, Some("demo-en"))
            .await,
        Ok(())
    );
}

#[laravel::test]
async fn ac_rbac_15_alt_text_needs_assets_edit_and_edit_or_translate_on_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (tess, eddie) = (user(&app, "tess"), user(&app, "eddie"));

    // Tess holds assets.edit and translate on demo-nl only.
    assert_eq!(access.alt_text(&tess, "demo-nl").await, Ok(()));
    let on_demo_en = access.alt_text(&tess, "demo-en").await;
    assert_denied_on(&on_demo_en, Some("demo-en"));
    let on_brand_b = access.alt_text(&tess, "brand-b-en").await;
    assert_denied_on(&on_brand_b, Some("brand-b-en"));
    // Eddie: Editor on demo.
    assert_eq!(access.alt_text(&eddie, "demo-en").await, Ok(()));
}

#[laravel::test]
async fn ac_rbac_26_the_view_filter_follows_the_assignments_that_cover_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);

    assert_eq!(
        access.view_filter(&user(&app, "nora"), "demo-en").await,
        ViewFilter::Panels(vec!["news".to_owned()])
    );
    assert_eq!(
        access.view_filter(&user(&app, "eddie"), "demo-en").await,
        ViewFilter::All
    );
    assert_eq!(
        access.view_filter(&user(&app, "bob"), "demo-en").await,
        ViewFilter::Nothing
    );
}

// --- What later ACs stand on -------------------------------------------------------------------

#[laravel::test]
async fn mini_note_boots_with_its_roles_in_registration_order() {
    let app = TestApp::builder()
        .configure(mini_note::configure)
        .build()
        .await;
    let roles = app.resolve::<Roles>();

    let handles: Vec<&str> = roles.iter().map(|role| role.handle()).collect();
    assert_eq!(handles, ["manager", "pub-only", "edit-only"]);

    let manager = roles.get("manager").expect("manager");
    assert_eq!(manager.label("en"), "Manager");
    assert_eq!(manager.capabilities(), Capability::ALL);
    // Declared with `allow([Edit])` and no label (AC-RBAC-06 reads this through `role_get`).
    let edit_only = roles.get("edit-only").expect("edit-only");
    assert_eq!(
        edit_only.leaf_actions(),
        [LeafAction::View, LeafAction::Edit]
    );
    assert_eq!(edit_only.label("en"), "Edit only");
    assert_eq!(edit_only.label("nl"), "Edit only");
    assert!(roles.get("no-such-role").is_none());
}

#[laravel::test]
async fn the_ux_registration_has_the_five_roles_of_admin_ux_4_7() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let roles = app.resolve::<Roles>();

    let handles: Vec<&str> = roles.iter().map(|role| role.handle()).collect();
    assert_eq!(
        handles,
        [
            "administrator",
            "publisher",
            "editor",
            "translator",
            "viewer"
        ]
    );
    let editor = roles.get("editor").expect("editor");
    assert_eq!(editor.label("en"), "Editor");
    // AC-RBAC-02 reads these through `role_get`.
    assert_eq!(editor.leaf_actions(), [LeafAction::View, LeafAction::Edit]);
    assert_eq!(
        editor.capabilities(),
        [
            Capability::RedirectsView,
            Capability::AssetsView,
            Capability::AssetsUpload,
            Capability::AssetsEdit,
        ]
    );
    assert!(
        roles
            .get("administrator")
            .expect("administrator")
            .holds(Capability::TrashEmpty)
    );
    assert!(
        !roles
            .get("publisher")
            .expect("publisher")
            .holds(Capability::UsersManage)
    );
}

/// A file that imports both preludes, as a site's `oxleaf.rs` next to its routes may: the bare
/// leaf actions of `oxleaf::prelude` meet no name of `laravel::prelude`, so using them compiles.
mod both_preludes {
    #[allow(unused_imports)]
    use laravel::prelude::*;
    use oxleaf::prelude::*;

    pub fn roles(ox: &mut Oxleaf) {
        ox.role(
            Role::new("both")
                .allow([View, Edit, Translate, Publish, Delete, Move])
                .capabilities([Capability::UsersManage]),
        );
    }
}

#[laravel::test]
async fn the_leaf_actions_of_the_prelude_sit_beside_laravel_prelude() {
    let app = TestApp::builder()
        .configure(|ox| {
            ox.site_group("main", |group| {
                group.site("main-en", |site| site.locale("en"));
            });
            both_preludes::roles(ox);
        })
        .build()
        .await;

    let roles = app.resolve::<Roles>();
    assert_eq!(
        roles.get("both").expect("both").leaf_actions(),
        LeafAction::ALL
    );
}

// --- Permission evaluation: what the ACs of later slices stand on -----------------------------

/// One assignment of a role.
fn grant(role: &str, scope: Scope, panels: PanelLimit) -> AssignmentInput {
    AssignmentInput {
        role: role.to_owned(),
        scope,
        panels,
    }
}

fn on_group(handle: &str) -> Scope {
    Scope::SiteGroup(handle.to_owned())
}

fn on_site(handle: &str) -> Scope {
    Scope::Site(handle.to_owned())
}

fn only(panels: &[&str]) -> PanelLimit {
    PanelLimit::Only(panels.iter().map(|panel| (*panel).to_owned()).collect())
}

/// Provisions an active user with these assignments and returns the user's principal in the
/// admin.
async fn provisioned(
    app: &TestApp,
    name: &str,
    email: &str,
    assignments: Vec<AssignmentInput>,
) -> Principal {
    let mut tx = app.storage().begin().await.expect("a transaction");
    let id = provision::user(
        &mut tx,
        ProvisionUser {
            id: None,
            name: name.to_owned(),
            email: email.to_owned(),
            admin_language: AdminLanguage::En,
            password: Some(FIXTURE_PASSWORD.to_owned()),
            status: UserStatus::Active,
            assignments,
            last_sign_in_at: None,
        },
    )
    .await
    .expect("the user is provisioned");
    tx.commit().await.expect("the commit");
    Principal::admin(id)
}

/// "Mo": Publisher on the site `demo-en` only.
async fn mo(app: &TestApp) -> Principal {
    provisioned(
        app,
        "Mo Mover",
        "mo@oxleaf.test",
        vec![grant("publisher", on_site("demo-en"), PanelLimit::All)],
    )
    .await
}

/// "Pia": Publisher on the site group `demo`, limited to the panel `news`.
async fn pia(app: &TestApp) -> Principal {
    provisioned(
        app,
        "Pia News",
        "pia@oxleaf.test",
        vec![grant("publisher", on_group("demo"), only(&["news"]))],
    )
    .await
}

/// "Pam": Editor on the site group `demo`, limited to the panel `pages`.
async fn pam(app: &TestApp) -> Principal {
    provisioned(
        app,
        "Pam Pages",
        "pam@oxleaf.test",
        vec![grant("editor", on_group("demo"), only(&["pages"]))],
    )
    .await
}

/// An agent token of `paula` through the CLI.
fn token_of_paula(app: &TestApp) -> Principal {
    Principal::cli_token(
        TokenId::new(),
        UserId::from_uuid(app.id("user.paula")).expect("never nil"),
    )
}

#[laravel::test]
async fn panel_limited_access_follows_the_panels_that_include_a_stored_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let nora = user(&app, "nora");
    let pam = pam(&app).await;
    let hello = leaf(&app, "leaf.helloOxleaf");

    // The News list includes the articles under `leaf.news`, on every site of the group.
    assert_eq!(access.leaf(&nora, View, hello, "demo-en").await, Ok(()));
    assert_eq!(access.leaf(&nora, Edit, hello, "demo-nl").await, Ok(()));
    assert_denied(
        access.leaf(&nora, Publish, hello, "demo-en").await,
        "publish",
        Some("demo-en"),
    );
    // `leaf.news` itself is a row of the Pages tree (an excluded leaf is included), not of the
    // News list.
    let news = leaf(&app, "leaf.news");
    assert_denied(
        access.leaf(&nora, View, news, "demo-en").await,
        "view",
        Some("demo-en"),
    );
    assert_eq!(access.leaf(&pam, View, news, "demo-en").await, Ok(()));
    assert_denied(
        access.leaf(&pam, View, hello, "demo-en").await,
        "view",
        Some("demo-en"),
    );
    for name in ["leaf.home", "leaf.about", "leaf.team", "leaf.categories"] {
        assert_eq!(
            access.leaf(&pam, Edit, leaf(&app, name), "demo-en").await,
            Ok(()),
            "{name}"
        );
    }
    for name in ["leaf.catProduct", "leaf.mainMenu", "leaf.settings"] {
        assert_denied(
            access.leaf(&pam, View, leaf(&app, name), "demo-en").await,
            "view",
            Some("demo-en"),
        );
    }
    // A leaf in the trash is evaluated at its kept parent: `leaf.oldPromo` was an article under
    // `leaf.news`.
    let old_promo = leaf(&app, "leaf.oldPromo");
    assert_eq!(access.leaf(&nora, View, old_promo, "demo-en").await, Ok(()));
    assert_denied(
        access.leaf(&pam, View, old_promo, "demo-en").await,
        "view",
        Some("demo-en"),
    );
    // The site must belong to the leaf's site group (step 1), whatever the principal holds.
    let ada = user(&app, "ada");
    let b_home = leaf(&app, "leaf.bHome");
    assert_eq!(access.leaf(&ada, View, b_home, "brand-b-en").await, Ok(()));
    assert_denied(
        access.leaf(&ada, View, b_home, "demo-en").await,
        "view",
        Some("demo-en"),
    );
    // An unknown leaf or site is denied.
    assert_denied(
        access.leaf(&ada, View, LeafId::new(), "demo-en").await,
        "view",
        Some("demo-en"),
    );
    assert_denied(
        access.leaf(&ada, View, hello, "no-such-site").await,
        "view",
        Some("no-such-site"),
    );
}

#[laravel::test]
async fn a_prospective_leaf_is_evaluated_at_its_parent_and_a_root_by_no_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (nora, eddie, tess) = (user(&app, "nora"), user(&app, "eddie"), user(&app, "tess"));
    let pam = pam(&app).await;
    let (home, news) = (leaf(&app, "leaf.home"), leaf(&app, "leaf.news"));

    // An article under News is in the News list; a page under Home is not.
    assert_eq!(
        access
            .leaf_at(&nora, Edit, Some(news), "article", "demo-en")
            .await,
        Ok(())
    );
    assert_denied(
        access
            .leaf_at(&nora, Edit, Some(home), "page", "demo-en")
            .await,
        "edit",
        Some("demo-en"),
    );
    assert_eq!(
        access
            .leaf_at(&pam, Edit, Some(home), "page", "demo-nl")
            .await,
        Ok(())
    );
    // The root is included by no panel: only an assignment without a panel limit allows it.
    assert_denied(
        access
            .leaf_at(&nora, Edit, None, "article", "demo-en")
            .await,
        "edit",
        Some("demo-en"),
    );
    assert_denied(
        access.leaf_at(&pam, Edit, None, "page", "demo-en").await,
        "edit",
        Some("demo-en"),
    );
    assert_eq!(
        access.leaf_at(&eddie, Edit, None, "page", "demo-en").await,
        Ok(())
    );
    // `translate` does not create; a parent of another group or an unknown parent is denied.
    assert_denied(
        access
            .leaf_at(&tess, Edit, Some(home), "page", "demo-nl")
            .await,
        "edit",
        Some("demo-nl"),
    );
    assert_denied(
        access
            .leaf_at(
                &eddie,
                Edit,
                Some(leaf(&app, "leaf.bHome")),
                "page",
                "demo-en",
            )
            .await,
        "edit",
        Some("demo-en"),
    );
    assert_denied(
        access
            .leaf_at(&eddie, Edit, Some(LeafId::new()), "page", "demo-en")
            .await,
        "edit",
        Some("demo-en"),
    );
}

#[laravel::test]
async fn update_needs_edit_or_translate_when_no_shared_field_changes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (tess, eddie, nora) = (user(&app, "tess"), user(&app, "eddie"), user(&app, "nora"));
    let about = leaf(&app, "leaf.about");

    assert_eq!(access.update(&tess, about, "demo-nl", false).await, Ok(()));
    assert_denied(
        access.update(&tess, about, "demo-nl", true).await,
        "edit",
        Some("demo-nl"),
    );
    assert_denied(
        access.update(&tess, about, "demo-en", false).await,
        "edit",
        Some("demo-en"),
    );
    assert_eq!(access.update(&eddie, about, "demo-en", true).await, Ok(()));
    assert_denied(
        access.update(&nora, about, "demo-en", false).await,
        "edit",
        Some("demo-en"),
    );
    assert_eq!(
        access
            .update(&nora, leaf(&app, "leaf.helloOxleaf"), "demo-en", true)
            .await,
        Ok(())
    );
}

#[laravel::test]
async fn move_and_reorder_need_move_on_every_site_where_the_subtree_is_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (paula, eddie) = (user(&app, "paula"), user(&app, "eddie"));
    let (mo, pia) = (mo(&app).await, pia(&app).await);
    let (about, team, services, hello) = (
        leaf(&app, "leaf.about"),
        leaf(&app, "leaf.team"),
        leaf(&app, "leaf.services"),
        leaf(&app, "leaf.helloOxleaf"),
    );

    assert_eq!(access.subtree_move(&paula, about, None).await, Ok(()));
    assert_eq!(
        access
            .subtree_move(&paula, about, Some(Some(services)))
            .await,
        Ok(())
    );
    assert_eq!(access.subtree_move(&paula, about, Some(None)).await, Ok(()));
    assert_denied(
        access.subtree_move(&eddie, about, None).await,
        "move",
        Some("demo-en"),
    );
    // `leaf.about` is enabled on both sites; Mo holds `move` on demo-en only.
    assert_denied(
        access.subtree_move(&mo, about, None).await,
        "move",
        Some("demo-nl"),
    );
    // `leaf.team` is enabled on demo-en only, so the new parent is checked there only.
    assert_eq!(access.subtree_move(&mo, team, None).await, Ok(()));
    assert_eq!(
        access.subtree_move(&mo, team, Some(Some(services))).await,
        Ok(())
    );
    // A panel-limited mover: the subtree is in its panel, the new parent must be too, and the
    // root is in no panel.
    assert_eq!(access.subtree_move(&pia, hello, None).await, Ok(()));
    assert_denied(
        access.subtree_move(&pia, hello, Some(Some(about))).await,
        "move",
        Some("demo-en"),
    );
    assert_denied(
        access.subtree_move(&pia, hello, Some(None)).await,
        "move",
        Some("demo-en"),
    );
    assert_denied(
        access.subtree_move(&paula, LeafId::new(), None).await,
        "move",
        None,
    );
}

#[laravel::test]
async fn delete_and_restore_need_delete_on_every_site_where_the_subtree_has_a_document() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (paula, eddie, tess) = (user(&app, "paula"), user(&app, "eddie"), user(&app, "tess"));
    let (mo, pia) = (mo(&app).await, pia(&app).await);
    let (about, team, old_promo) = (
        leaf(&app, "leaf.about"),
        leaf(&app, "leaf.team"),
        leaf(&app, "leaf.oldPromo"),
    );

    assert_eq!(access.subtree_delete(&paula, about).await, Ok(()));
    assert_denied(
        access.subtree_delete(&eddie, about).await,
        "delete",
        Some("demo-en"),
    );
    assert_denied(
        access.subtree_delete(&tess, about).await,
        "delete",
        Some("demo-en"),
    );
    // `leaf.about` has a document on demo-nl; `leaf.team` only on demo-en.
    assert_denied(
        access.subtree_delete(&mo, about).await,
        "delete",
        Some("demo-nl"),
    );
    assert_eq!(access.subtree_delete(&mo, team).await, Ok(()));
    // A restore: the trash item `leaf.oldPromo` has a document on demo-en only, and is evaluated
    // at its kept place under `leaf.news`.
    assert_eq!(access.subtree_delete(&paula, old_promo).await, Ok(()));
    assert_eq!(access.subtree_delete(&mo, old_promo).await, Ok(()));
    assert_eq!(access.subtree_delete(&pia, old_promo).await, Ok(()));
    assert_denied(
        access.subtree_delete(&pia, about).await,
        "delete",
        Some("demo-en"),
    );
}

#[laravel::test]
async fn install_wide_capabilities_are_held_through_any_assignment() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (ada, paula, eddie, tess) = (
        user(&app, "ada"),
        user(&app, "paula"),
        user(&app, "eddie"),
        user(&app, "tess"),
    );

    assert_eq!(
        access
            .capability(&eddie, Capability::AssetsUpload, None)
            .await,
        Ok(())
    );
    assert_denied(
        access
            .capability(&tess, Capability::AssetsUpload, None)
            .await,
        "assets.upload",
        None,
    );
    assert_eq!(
        access.capability(&tess, Capability::AssetsEdit, None).await,
        Ok(())
    );
    // An install-wide capability ignores the site it is asked for.
    assert_eq!(
        access
            .capability(&tess, Capability::AssetsEdit, Some("brand-b-en"))
            .await,
        Ok(())
    );
    assert_denied(
        access
            .capability(&paula, Capability::UsersManage, None)
            .await,
        "users.manage",
        None,
    );
    assert_eq!(
        access.capability(&ada, Capability::AuditView, None).await,
        Ok(())
    );
    assert_denied(
        access
            .capability(&paula, Capability::TrashEmpty, None)
            .await,
        "trash.empty",
        None,
    );
    assert_eq!(
        access.capability(&ada, Capability::TrashEmpty, None).await,
        Ok(())
    );
    // A scoped capability needs a site.
    assert_denied(
        access
            .capability(&ada, Capability::RedirectsView, None)
            .await,
        "redirects.view",
        None,
    );
}

#[laravel::test]
async fn an_agent_token_is_denied_and_a_scheduler_principal_passes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let about = leaf(&app, "leaf.about");
    let mcp = Principal::mcp(
        TokenId::new(),
        UserId::from_uuid(app.id("user.ada")).expect("never nil"),
    );

    for token in [token_of_paula(&app), mcp] {
        assert_denied(
            access.leaf(&token, View, about, "demo-en").await,
            "view",
            Some("demo-en"),
        );
        assert_denied(
            access.leaf_at(&token, Edit, None, "page", "demo-en").await,
            "edit",
            Some("demo-en"),
        );
        assert_denied(
            access
                .capability(&token, Capability::AssetsView, None)
                .await,
            "assets.view",
            None,
        );
        assert_denied(
            access
                .capability(&token, Capability::TrashEmpty, None)
                .await,
            "trash.empty",
            None,
        );
        assert!(access.alt_text(&token, "demo-en").await.is_err());
        assert!(access.subtree_move(&token, about, None).await.is_err());
        assert!(access.subtree_delete(&token, about).await.is_err());
        assert_denied(
            access
                .assignable(&token, &grant("viewer", on_group("demo"), PanelLimit::All))
                .await,
            "users.manage",
            None,
        );
        assert!(!access.can_reference(&token, "demo").await);
        assert_eq!(
            access.view_filter(&token, "demo-en").await,
            ViewFilter::Nothing
        );
        assert_eq!(
            access.summary(&token).await,
            AccessSummary {
                sites: Vec::new(),
                capabilities: Vec::new(),
            }
        );
        let mut tx = app.storage().begin().await.expect("a transaction");
        let scope = access.read_scope(&token, "demo-en", &mut tx).await;
        tx.rollback().await.expect("the rollback");
        assert_eq!(
            scope.expect_err("a token gets no read scope yet").kind,
            ErrorKind::PermissionDenied
        );
    }

    // A scheduler principal carries the actor of the write that caused the job and is not
    // authorized again; the site must still belong to the leaf's group.
    let scheduler = app.as_user("bob").source(Source::Scheduler);
    let scheduler = scheduler.principal();
    assert_eq!(
        access.leaf(scheduler, Publish, about, "demo-en").await,
        Ok(())
    );
    assert_denied(
        access
            .leaf(scheduler, Publish, leaf(&app, "leaf.bHome"), "demo-en")
            .await,
        "publish",
        Some("demo-en"),
    );
    assert_eq!(access.subtree_delete(scheduler, about).await, Ok(()));
    assert_eq!(
        access
            .capability(scheduler, Capability::TrashEmpty, None)
            .await,
        Ok(())
    );
}

#[laravel::test]
async fn a_user_who_is_not_active_holds_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let about = leaf(&app, "leaf.about");

    // Dirk is deactivated and Ivy invited; both hold Editor on demo.
    for name in ["dirk", "ivy"] {
        let principal = user(&app, name);
        assert_denied(
            access.leaf(&principal, View, about, "demo-en").await,
            "view",
            Some("demo-en"),
        );
        assert_denied(
            access
                .capability(&principal, Capability::AssetsView, None)
                .await,
            "assets.view",
            None,
        );
        assert!(!access.can_reference(&principal, "demo").await, "{name}");
        assert_eq!(
            access.view_filter(&principal, "demo-en").await,
            ViewFilter::Nothing
        );
        assert!(access.summary(&principal).await.sites.is_empty(), "{name}");
    }
}

#[laravel::test]
async fn an_assignment_whose_role_is_no_longer_registered_grants_nothing() {
    let app = mini_note::build().await;
    let first = leaf(&app, "note.first");
    let access_before = access(&app);
    assert_eq!(
        access_before
            .leaf(&user(&app, "ed"), Edit, first, "g-en")
            .await,
        Ok(())
    );

    // The app rebuilt over the same database without `edit-only`: `ed`'s assignment stays stored.
    let rebuilt = TestApp::builder()
        .configure(mini_note::configure_without_edit_only)
        .reuse(&app.store())
        .build()
        .await;
    let access = access(&rebuilt);
    let ed = user(&rebuilt, "ed");
    assert_denied(
        access.leaf(&ed, View, first, "g-en").await,
        "view",
        Some("g-en"),
    );
    assert!(!access.can_reference(&ed, "g").await);
    assert!(access.summary(&ed).await.sites.is_empty());
    assert_eq!(
        access
            .leaf(&user(&rebuilt, "mia"), View, first, "g-en")
            .await,
        Ok(())
    );
    let stored = rebuilt
        .database()
        .query(
            "SELECT role FROM oxleaf_role_assignments WHERE user_id = $1",
            &[json!(fixture_id("user.ed").to_string())],
        )
        .await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0]["role"], "edit-only");
}

#[laravel::test]
async fn access_reads_the_assignments_at_every_call() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let nora = user(&app, "nora");
    let nora_id = json!(fixture_id("user.nora").to_string());
    assert_eq!(
        access.view_filter(&nora, "demo-en").await,
        ViewFilter::Panels(vec!["news".to_owned()])
    );

    let mut tx = app.storage().begin().await.expect("a transaction");
    let changed = framework_execute(
        &mut tx,
        "UPDATE oxleaf_role_assignments SET panels = NULL WHERE user_id = $1",
        std::slice::from_ref(&nora_id),
    )
    .await;
    tx.commit().await.expect("the commit");
    assert_eq!(changed, 1);
    assert_eq!(access.view_filter(&nora, "demo-en").await, ViewFilter::All);
    assert_eq!(
        access
            .leaf(&nora, View, leaf(&app, "leaf.about"), "demo-en")
            .await,
        Ok(())
    );

    let mut tx = app.storage().begin().await.expect("a transaction");
    framework_execute(
        &mut tx,
        "UPDATE oxleaf_users SET status = 'deactivated' WHERE id = $1",
        &[nora_id],
    )
    .await;
    tx.commit().await.expect("the commit");
    assert_eq!(
        access.view_filter(&nora, "demo-en").await,
        ViewFilter::Nothing
    );
}

#[laravel::test]
async fn access_answers_while_an_action_holds_its_transaction() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let eddie = user(&app, "eddie");
    let about = leaf(&app, "leaf.about");

    // The dispatcher authorizes after it began the action's transaction (actions.md 3.4); on
    // SQLite that transaction holds the write lock, which `Access` must not wait for.
    let tx = app.storage().begin().await.expect("a transaction");
    let answer = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        access.leaf(&eddie, Edit, about, "demo-en"),
    )
    .await
    .expect("Access answers without waiting for the open transaction");
    tx.rollback().await.expect("the rollback");
    assert_eq!(answer, Ok(()));
}

#[laravel::test]
async fn an_assignment_is_assignable_only_within_what_the_actor_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let (ada, eddie, nora, tess) = (
        user(&app, "ada"),
        user(&app, "eddie"),
        user(&app, "nora"),
        user(&app, "tess"),
    );
    let escalation = |result: Result<(), oxleaf::Error>, permission: &str, site: Option<&str>| {
        let error = result.clone().expect_err("an escalation");
        assert!(
            matches!(
                &error.data,
                ErrorData::PermissionDenied { reason: Some(reason), .. } if reason == "escalation"
            ),
            "{error:?}"
        );
        assert_denied(result, permission, site);
    };

    // An Administrator of every site assigns everything; no role is special-cased. Its role has
    // no `translate`, but `edit` allows everything `translate` does (12.5).
    for role in [
        "administrator",
        "publisher",
        "editor",
        "translator",
        "viewer",
    ] {
        assert_eq!(
            access
                .assignable(&ada, &grant(role, on_group("demo"), PanelLimit::All))
                .await,
            Ok(()),
            "{role}"
        );
    }
    // Eddie (Editor on demo) holds no `publish`.
    escalation(
        access
            .assignable(
                &eddie,
                &grant("publisher", on_group("demo"), PanelLimit::All),
            )
            .await,
        "publish",
        Some("demo-en"),
    );
    assert_eq!(
        access
            .assignable(
                &eddie,
                &grant("editor", on_site("demo-nl"), PanelLimit::All)
            )
            .await,
        Ok(())
    );
    // Eddie holds nothing on Brand B.
    escalation(
        access
            .assignable(
                &eddie,
                &grant("viewer", on_group("brand-b"), PanelLimit::All),
            )
            .await,
        "view",
        Some("brand-b-en"),
    );
    // Nora's assignment is limited to News: she assigns within that panel only.
    escalation(
        access
            .assignable(&nora, &grant("viewer", on_group("demo"), PanelLimit::All))
            .await,
        "view",
        Some("demo-en"),
    );
    assert_eq!(
        access
            .assignable(&nora, &grant("editor", on_group("demo"), only(&["news"])))
            .await,
        Ok(())
    );
    escalation(
        access
            .assignable(
                &nora,
                &grant("editor", on_group("demo"), only(&["news", "pages"])),
            )
            .await,
        "view",
        Some("demo-en"),
    );
    // Tess translates on demo-nl only, and holds no `assets.upload`.
    assert_eq!(
        access
            .assignable(
                &tess,
                &grant("translator", on_site("demo-nl"), PanelLimit::All)
            )
            .await,
        Ok(())
    );
    escalation(
        access
            .assignable(
                &tess,
                &grant("translator", on_group("demo"), PanelLimit::All),
            )
            .await,
        "translate",
        Some("demo-en"),
    );
    // Tess holds no `edit` on demo-nl, so Editor there is not hers to give; a user who holds
    // Editor and Translator on demo-nl gives it.
    let tess_on_nl = provisioned(
        &app,
        "Tess Two",
        "tess2@oxleaf.test",
        vec![
            grant("editor", on_site("demo-nl"), PanelLimit::All),
            grant("translator", on_site("demo-nl"), PanelLimit::All),
        ],
    )
    .await;
    assert_eq!(
        access
            .assignable(
                &tess_on_nl,
                &grant("editor", on_site("demo-nl"), PanelLimit::All)
            )
            .await,
        Ok(())
    );
    escalation(
        access
            .assignable(&tess, &grant("editor", on_site("demo-nl"), PanelLimit::All))
            .await,
        "edit",
        Some("demo-nl"),
    );
    // Eddie's `edit` counts as `translate`.
    assert_eq!(
        access
            .assignable(
                &eddie,
                &grant("translator", on_group("demo"), PanelLimit::All)
            )
            .await,
        Ok(())
    );
    // A Publisher on demo-en only holds nothing on demo-nl.
    let mo = mo(&app).await;
    escalation(
        access
            .assignable(&mo, &grant("publisher", on_group("demo"), PanelLimit::All))
            .await,
        "view",
        Some("demo-nl"),
    );
    // An unregistered role gives nothing; the action reports it as `InvalidInput`.
    assert_eq!(
        access
            .assignable(
                &eddie,
                &grant("no-such-role", on_group("demo"), PanelLimit::All)
            )
            .await,
        Ok(())
    );
}

/// The data form of `leaves().site(site).working_draft().within(scope)`.
fn working_draft(site: &str, scope: ReadScope) -> QuerySpec {
    QuerySpec {
        site: Some(site.to_owned()),
        variant: Variant::Draft,
        include_absent: false,
        content_types: None,
        ids: None,
        tree: None,
        scope,
        filters: Vec::new(),
        statuses: None,
        matching: None,
        order: Vec::new(),
        limit: None,
        offset: 0,
        load: Load::Summaries,
        child_count: false,
        values: Vec::new(),
    }
}

/// The number of leaves of a site that a read scoped by `Access::read_scope` returns, read in
/// one transaction.
async fn scoped_count(app: &TestApp, principal: &Principal, site: &str) -> u64 {
    let mut tx = app.storage().begin().await.expect("a transaction");
    let scope = access(app)
        .read_scope(principal, site, &mut tx)
        .await
        .expect("a read scope");
    let count = tx
        .count(&working_draft(site, scope))
        .await
        .expect("a count");
    tx.rollback().await.expect("the rollback");
    count
}

#[laravel::test]
async fn the_read_scope_restricts_a_read_to_the_view_filter() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let unrestricted = |site: &str| working_draft(site, ReadScope::all());
    let every_en = storage
        .count(&unrestricted("demo-en"))
        .await
        .expect("a count");
    let every_nl = storage
        .count(&unrestricted("demo-nl"))
        .await
        .expect("a count");
    assert!(every_en > 30, "{every_en}");

    assert_eq!(
        scoped_count(&app, &user(&app, "eddie"), "demo-en").await,
        every_en
    );
    assert_eq!(
        scoped_count(&app, &user(&app, "tess"), "demo-nl").await,
        every_nl
    );
    assert_eq!(scoped_count(&app, &user(&app, "bob"), "demo-en").await, 0);
    assert_eq!(scoped_count(&app, &user(&app, "dirk"), "demo-en").await, 0);
    // The News list: the 25 articles under `leaf.news` (the trashed one is not read).
    assert_eq!(scoped_count(&app, &user(&app, "nora"), "demo-en").await, 25);
    // The Pages tree: `leaf.home`, its seven children and `leaf.team` (storage.md AC-QUERY-31).
    assert_eq!(scoped_count(&app, &pam(&app).await, "demo-en").await, 9);
    // A single panel reads its one leaf; a list panel the children of its content type.
    let data = provisioned(
        &app,
        "Dana Data",
        "dana@oxleaf.test",
        vec![grant(
            "viewer",
            on_group("demo"),
            only(&["categories", "settings"]),
        )],
    )
    .await;
    assert_eq!(scoped_count(&app, &data, "demo-en").await, 4);
}

#[laravel::test]
async fn the_summary_lists_the_sites_panels_and_capabilities_a_user_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);
    let site = |handle: &str,
                leaf_actions: &[LeafAction],
                capabilities: &[Capability],
                panels: &[&str],
                panel_actions: &[LeafAction]| SiteAccess {
        site: handle.to_owned(),
        site_group: if handle == "brand-b-en" {
            "brand-b"
        } else {
            "demo"
        }
        .to_owned(),
        leaf_actions: leaf_actions.to_vec(),
        capabilities: capabilities.to_vec(),
        panels: panels
            .iter()
            .map(|panel| PanelAccess {
                panel: (*panel).to_owned(),
                leaf_actions: panel_actions.to_vec(),
            })
            .collect(),
    };
    let demo_panels = ["pages", "news", "categories", "main-menu", "settings"];

    // Nora (the values of AC-RBAC-21).
    assert_eq!(
        access.summary(&user(&app, "nora")).await,
        AccessSummary {
            sites: ["demo-en", "demo-nl"]
                .map(|handle| site(
                    handle,
                    &[View, Edit],
                    &[Capability::RedirectsView],
                    &["news"],
                    &[View, Edit],
                ))
                .to_vec(),
            capabilities: vec![
                Capability::AssetsView,
                Capability::AssetsUpload,
                Capability::AssetsEdit,
            ],
        }
    );
    // Tess (the values of AC-RBAC-22).
    assert_eq!(
        access.summary(&user(&app, "tess")).await,
        AccessSummary {
            sites: vec![
                site("demo-en", &[View], &[], &demo_panels, &[View]),
                site(
                    "demo-nl",
                    &[View, Translate],
                    &[],
                    &demo_panels,
                    &[View, Translate]
                ),
            ],
            capabilities: vec![Capability::AssetsView, Capability::AssetsEdit],
        }
    );
    // Ada: every site, every install-wide capability.
    let admin = [View, Edit, Publish, Delete, Move];
    let redirects = [Capability::RedirectsView, Capability::RedirectsManage];
    assert_eq!(
        access.summary(&user(&app, "ada")).await,
        AccessSummary {
            sites: vec![
                site("demo-en", &admin, &redirects, &demo_panels, &admin),
                site("demo-nl", &admin, &redirects, &demo_panels, &admin),
                site(
                    "brand-b-en",
                    &admin,
                    &redirects,
                    &["pages", "news", "settings"],
                    &admin
                ),
            ],
            capabilities: Capability::ALL
                .into_iter()
                .filter(|capability| !capability.is_scoped())
                .collect(),
        }
    );
    // Bob: Brand B only.
    let bob = access.summary(&user(&app, "bob")).await;
    assert_eq!(
        bob.sites
            .iter()
            .map(|site| site.site.as_str())
            .collect::<Vec<_>>(),
        ["brand-b-en"]
    );
}

//! RBAC: roles in code, role assignments and permission evaluation.
//!
//! The tests whose names start with `ac_` are the checks of their ACs; the others check what later
//! ACs stand on.

use std::sync::Arc;

use oxleaf::ErrorKind;
use oxleaf::action::{ErrorData, Principal, Source};
use oxleaf::auth::provision::{self, ProvisionUser};
use oxleaf::auth::{
    Access, AccessSummary, AdminLanguage, AssignmentInput, Capability, DeactivateUser, InviteUser,
    LeafAction, PanelAccess, PanelLimit, Role, Roles, Scope, SiteAccess, UpdateUser, UserStatus,
    ViewFilter,
};
use oxleaf::id::{LeafId, TokenId, UserId};
use oxleaf::query::{Load, QuerySpec, ReadScope};
use oxleaf::storage::Version;
use oxleaf::storage::{StorageRead, Variant};
use oxleaf::testing::{
    BootFailure, FIXTURE_PASSWORD, Fixture, SeedUser, TestApp, fixture_id, framework_execute,
};
use serde_json::json;

use crate::schemas::{mini_note, mini_note_ext};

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

/// The first line of the role errors (boot check 4): Oxleaf's message starts with `oxleaf: `.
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
async fn ac_rbac_12_the_picker_lists_the_categories_outside_noras_panels_as_references() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = app
        .as_user("nora")
        .read_json(
            "leaf_search",
            json!({ "site": "demo-en", "scope": "picker", "content_types": ["category"] }),
        )
        .await
        .expect("nora may reference the leaves of demo");

    assert_eq!(page["total"], 3, "{page:#}");
    let items = page["items"].as_array().expect("items");
    let listed: Vec<(String, &str)> = items
        .iter()
        .map(|item| {
            (
                item["leaf"].as_str().expect("a leaf").to_owned(),
                item["title"].as_str().expect("a title"),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (fixture_id("leaf.catCommunity").to_string(), "Community"),
            (fixture_id("leaf.catEngineering").to_string(), "Engineering"),
            (fixture_id("leaf.catProduct").to_string(), "Product"),
        ]
    );
    for item in items {
        assert!(item["path"].is_string(), "{item}");
        assert!(item.get("fields").is_none(), "{item}");
    }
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

/// An agent token of `paula` through the CLI that does not exist (never created, or revoked).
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
    // The site must belong to the leaf's site group, whatever the principal holds.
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
async fn an_agent_token_that_does_not_exist_holds_nothing_and_a_scheduler_principal_passes() {
    // What a token that does exist holds is tested in atok.rs.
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
            format!("{:?}", scope.expect("the read scope of a principal")),
            format!("{:?}", ReadScope::none())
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

    // The dispatcher authorizes after it began the action's transaction; on SQLite that transaction
    // holds the write lock, which `Access` must not wait for.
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

    // An Administrator of every site assigns everything; no role is special-cased. Its role has no
    // `translate`, but `edit` allows everything `translate` does.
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
    // The Pages tree: `leaf.home`, its seven children and `leaf.team`.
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

/// A read as a user of the app, in the admin.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn read(
    app: &TestApp,
    name: &str,
    operation: &str,
    input: serde_json::Value,
) -> Result<serde_json::Value, oxleaf::Error> {
    app.as_user(name).read_json(operation, input).await
}

/// `session_get` in a fresh session of a fixture user.
async fn session_view(app: &TestApp, name: &str) -> serde_json::Value {
    let input = oxleaf::auth::SignIn {
        email: format!("{name}@oxleaf.test"),
        password: FIXTURE_PASSWORD.into(),
    };
    let started = app
        .scope(async move || oxleaf::auth::sign_in(input).await)
        .await
        .unwrap_or_else(|error| panic!("{name} signs in: {error}"));
    app.with_session(&started)
        .read_json("session_get", json!({}))
        .await
        .unwrap_or_else(|error| panic!("{name}'s session_get: {error}"))
}

/// The access summary of `session_get` as `[site, leaf_actions, capabilities, panels]` per site,
/// each panel as `[panel, leaf_actions]`.
fn sites_of(access: &serde_json::Value) -> Vec<serde_json::Value> {
    access["sites"]
        .as_array()
        .expect("sites")
        .iter()
        .map(|site| {
            let panels: Vec<serde_json::Value> = site["panels"]
                .as_array()
                .expect("panels")
                .iter()
                .map(|panel| json!([panel["panel"], panel["leaf_actions"]]))
                .collect();
            json!([
                site["site"],
                site["leaf_actions"],
                site["capabilities"],
                panels
            ])
        })
        .collect()
}

#[laravel::test]
async fn ac_rbac_01_role_list_returns_the_roles_in_order_with_their_holder_counts() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let roles = read(&app, "ada", "role_list", json!({}))
        .await
        .expect("ada holds users.manage");

    let rows: Vec<(String, u64)> = roles["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|role| {
            (
                role["handle"].as_str().expect("a handle").to_owned(),
                role["user_count"].as_u64().expect("a count"),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("administrator".to_owned(), 1),
            ("publisher".to_owned(), 2),
            ("editor".to_owned(), 4),
            ("translator".to_owned(), 1),
            ("viewer".to_owned(), 1),
        ]
    );
    assert_eq!(
        roles["items"][2],
        json!({ "handle": "editor", "label": "Editor", "description": null, "user_count": 4 })
    );
}

#[laravel::test]
async fn ac_rbac_02_role_get_lists_the_permissions_and_the_holders_of_a_role() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let editor = read(&app, "ada", "role_get", json!({ "role": "editor" }))
        .await
        .expect("ada holds users.manage");

    assert_eq!(editor["handle"], "editor");
    assert_eq!(editor["leaf_actions"], json!(["view", "edit"]));
    assert_eq!(
        editor["capabilities"],
        json!([
            "redirects.view",
            "assets.view",
            "assets.upload",
            "assets.edit"
        ])
    );
    let holders = editor["assigned_to"].as_array().expect("holders");
    let names: Vec<&str> = holders
        .iter()
        .map(|holder| holder["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(
        names,
        [
            "Dirk Deactivated",
            "Eddie Editor",
            "Ivy Invited",
            "Nora News"
        ]
    );
    let nora = &holders[3];
    assert_eq!(nora["panels"], json!(["news"]));
    assert_eq!(nora["user"], json!(fixture_id("user.nora").to_string()));
    assert_eq!(nora["scope"], json!({ "site_group": "demo" }));
    for holder in &holders[..3] {
        assert_eq!(holder["panels"], "all", "{holder}");
    }
}

#[laravel::test]
async fn ac_rbac_03_the_role_reads_need_users_manage() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let list = read(&app, "paula", "role_list", json!({})).await;
    let get = read(&app, "paula", "role_get", json!({ "role": "editor" })).await;

    for result in [list, get] {
        let error = result.expect_err("paula lacks users.manage");
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
        assert_eq!(
            error.data,
            ErrorData::PermissionDenied {
                permission: Some("users.manage".to_owned()),
                site: None,
                reason: None
            }
        );
    }
}

#[laravel::test]
async fn ac_rbac_06_a_role_without_label_is_labelled_by_its_humanized_handle() {
    let app = mini_note::build().await;

    let role = read(&app, "mia", "role_get", json!({ "role": "edit-only" }))
        .await
        .expect("mia holds users.manage");

    assert_eq!(role["leaf_actions"], json!(["view", "edit"]));
    assert_eq!(role["label"], "Edit only");
    assert_eq!(role["capabilities"], json!([]));
    assert_eq!(role["assigned_to"][0]["name"], "Ed Editor");
}

#[laravel::test]
async fn ac_rbac_21_session_get_gives_nora_the_news_panel_on_both_demo_sites() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let view = session_view(&app, "nora").await;

    let site = |handle: &str| {
        json!([
            handle,
            ["view", "edit"],
            ["redirects.view"],
            [["news", ["view", "edit"]]]
        ])
    };
    assert_eq!(
        sites_of(&view["access"]),
        [site("demo-en"), site("demo-nl")]
    );
    assert_eq!(
        view["access"]["capabilities"],
        json!(["assets.view", "assets.upload", "assets.edit"])
    );
}

#[laravel::test]
async fn ac_rbac_22_session_get_gives_tess_her_two_sites_with_every_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let view = session_view(&app, "tess").await;

    let panels = |actions: serde_json::Value| -> serde_json::Value {
        json!(
            ["pages", "news", "categories", "main-menu", "settings"]
                .map(|panel| json!([panel, actions.clone()]))
        )
    };
    assert_eq!(
        sites_of(&view["access"]),
        [
            json!(["demo-en", ["view"], [], panels(json!(["view"]))]),
            json!([
                "demo-nl",
                ["view", "translate"],
                [],
                panels(json!(["view", "translate"]))
            ]),
        ]
    );
    assert_eq!(
        view["access"]["capabilities"],
        json!(["assets.view", "assets.edit"])
    );
}

#[laravel::test]
async fn ac_rbac_30_an_unknown_role_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = read(&app, "ada", "role_get", json!({ "role": "no-such-role" }))
        .await
        .expect_err("no such role");

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    assert_eq!(
        error.data,
        ErrorData::NotFound {
            resource: "role".to_owned(),
            id: Some("no-such-role".to_owned())
        }
    );
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn role_get_orders_the_holders_by_name_and_scope() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let administrator = read(&app, "ada", "role_get", json!({ "role": "administrator" }))
        .await
        .expect("ada holds users.manage");
    let publisher = read(&app, "ada", "role_get", json!({ "role": "publisher" }))
        .await
        .expect("ada holds users.manage");
    let translator = read(&app, "ada", "role_get", json!({ "role": "translator" }))
        .await
        .expect("ada holds users.manage");

    let ada = fixture_id("user.ada").to_string();
    // One entry per assignment: Ada on both groups, Brand B after Oxleaf Demo by handle.
    assert_eq!(
        administrator["assigned_to"],
        json!([
            { "user": ada, "name": "Ada Admin", "scope": { "site_group": "brand-b" }, "panels": "all" },
            { "user": ada, "name": "Ada Admin", "scope": { "site_group": "demo" }, "panels": "all" },
        ])
    );
    assert_eq!(administrator["capabilities"], json!(Capability::ALL));
    let names: Vec<&str> = publisher["assigned_to"]
        .as_array()
        .expect("holders")
        .iter()
        .map(|holder| holder["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["Bob Brand", "Paula Publisher"]);
    assert_eq!(
        translator["assigned_to"][0]["scope"],
        json!({ "site": "demo-nl" })
    );
    // A handle that is not a type handle does not decode.
    let error = read(&app, "ada", "role_get", json!({ "role": "No Such Role" }))
        .await
        .expect_err("not a handle");
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
}

#[laravel::test]
async fn role_labels_and_descriptions_follow_the_readers_admin_language() {
    let app = TestApp::builder()
        .configure(|ox| {
            ox.site_group("g", |group| {
                group.site("g-en", |site| site.locale("en"));
            });
            ox.role(
                oxleaf::auth::Role::new("chief")
                    .label("en", "Chief")
                    .label("nl", "Hoofd")
                    .description("en", "Runs everything.")
                    .allow(LeafAction::ALL)
                    .capabilities(Capability::ALL),
            );
            ox.role(oxleaf::auth::Role::new("reader").allow([View]));
        })
        .user(oxleaf::testing::SeedUser {
            name: "Noor Chief",
            email: "noor@oxleaf.test",
            admin_language: "nl",
            assignments: vec![("chief", "g", None)],
        })
        .user(oxleaf::testing::SeedUser {
            name: "Emma Chief",
            email: "emma@oxleaf.test",
            admin_language: "en",
            assignments: vec![("chief", "g", None)],
        })
        .build()
        .await;

    let in_dutch = read(&app, "noor", "role_list", json!({}))
        .await
        .expect("noor holds users.manage");
    let in_english = read(&app, "emma", "role_list", json!({}))
        .await
        .expect("emma holds users.manage");

    assert_eq!(
        in_dutch["items"],
        json!([
            { "handle": "chief", "label": "Hoofd", "description": "Runs everything.", "user_count": 2 },
            { "handle": "reader", "label": "Reader", "description": null, "user_count": 0 },
        ])
    );
    assert_eq!(in_english["items"][0]["label"], "Chief");
    let reader = read(&app, "noor", "role_get", json!({ "role": "reader" }))
        .await
        .expect("a role nobody holds");
    assert_eq!(
        reader,
        json!({
            "handle": "reader", "label": "Reader", "description": null,
            "leaf_actions": ["view"], "capabilities": [], "assigned_to": []
        })
    );
}

/// The identifier of a fixture user.
fn user_id(app: &TestApp, name: &str) -> UserId {
    UserId::from_uuid(app.id(&format!("user.{name}"))).expect("never nil")
}

/// `ada` replaces the assignments of a fixture user at the user's current version.
async fn reassigned_by_ada(app: &TestApp, name: &str, assignments: Vec<AssignmentInput>) {
    let user = user_id(app, name);
    let version = current_version(app, user).await;
    app.as_user("ada")
        .dispatch(UpdateUser {
            user,
            base_version: version,
            name: None,
            admin_language: None,
            assignments: Some(assignments),
        })
        .await
        .unwrap_or_else(|error| panic!("ada reassigns {name}: {error}"));
}

/// The version of a user, through `user_get` as `ada`.
async fn current_version(app: &TestApp, user: UserId) -> Version {
    let version = read(app, "ada", "user_get", json!({ "user": user }))
        .await
        .expect("ada reads the user")["version"]
        .as_u64()
        .expect("a version");
    Version::new(version).expect("a version from 1")
}

/// `InviteUser` for `x@oxleaf.test` with one assignment.
fn invite_x(assignment: AssignmentInput) -> InviteUser {
    InviteUser {
        name: "X".to_owned(),
        email: "x@oxleaf.test".to_owned(),
        admin_language: AdminLanguage::En,
        assignments: vec![assignment],
    }
}

/// The number of users `ada` lists.
async fn user_count(app: &TestApp) -> u64 {
    read(app, "ada", "user_list", json!({}))
        .await
        .expect("ada lists the users")["total"]
        .as_u64()
        .expect("a total")
}

/// Asserts the `PermissionDenied` error of an assignment the actor does not hold.
#[track_caller]
fn assert_escalation(error: &oxleaf::Error) {
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert!(
        matches!(&error.data, ErrorData::PermissionDenied { reason: Some(reason), .. } if reason == "escalation"),
        "{error:?}"
    );
}

/// The (role, scope, panels) of each assignment of a user, through `user_get` as `ada`.
async fn assignments_of(app: &TestApp, name: &str) -> Vec<serde_json::Value> {
    read(
        app,
        "ada",
        "user_get",
        json!({ "user": user_id(app, name) }),
    )
    .await
    .expect("ada reads the user")["assignments"]
        .as_array()
        .expect("assignments")
        .iter()
        .map(|a| json!([a["role"], a["scope"], a["panels"]]))
        .collect()
}

/// The setup of AC-RBAC-16: `ada` made `bob` Administrator on `brand-b`.
async fn bob_administers_brand_b(app: &TestApp) {
    reassigned_by_ada(
        app,
        "bob",
        vec![grant("administrator", on_group("brand-b"), PanelLimit::All)],
    )
    .await;
}

#[laravel::test]
async fn ac_rbac_16_an_administrator_of_one_group_invites_only_into_that_group() {
    let app = TestApp::fixture(Fixture::Ux).await;
    bob_administers_brand_b(&app).await;
    let bob = app.as_user("bob");

    let demo = bob
        .dispatch(invite_x(grant("editor", on_group("demo"), PanelLimit::All)))
        .await
        .expect_err("bob holds nothing on demo");
    assert_escalation(&demo);
    assert_eq!(user_count(&app).await, 8);
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());

    let brand_b = bob
        .dispatch(invite_x(grant(
            "editor",
            on_group("brand-b"),
            PanelLimit::All,
        )))
        .await
        .expect("bob administers brand-b");
    assert_eq!(user_count(&app).await, 9);
    assert_eq!(app.mailbox().len(), 1);
    assert_eq!(app.mailbox()[0].to, "x@oxleaf.test");
    let x = read(&app, "ada", "user_get", json!({ "user": brand_b.user }))
        .await
        .expect("ada reads x");
    assert_eq!(x["email"], "x@oxleaf.test");
}

#[laravel::test]
async fn ac_rbac_17_an_administrator_limited_to_a_panel_invites_only_within_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    reassigned_by_ada(
        &app,
        "nora",
        vec![grant("administrator", on_group("demo"), only(&["news"]))],
    )
    .await;
    let nora = app.as_user("nora");

    let all = nora
        .dispatch(invite_x(grant("editor", on_group("demo"), PanelLimit::All)))
        .await
        .expect_err("nora holds demo for the news panel only");
    let news = nora
        .dispatch(invite_x(grant("editor", on_group("demo"), only(&["news"]))))
        .await;

    assert_escalation(&all);
    news.expect("nora may give the news panel");
    assert_eq!(user_count(&app).await, 9);
}

#[laravel::test]
async fn ac_rbac_18_an_administrator_of_one_site_invites_only_onto_that_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    reassigned_by_ada(
        &app,
        "eddie",
        vec![grant("administrator", on_site("demo-en"), PanelLimit::All)],
    )
    .await;
    let eddie = app.as_user("eddie");

    let group = eddie
        .dispatch(invite_x(grant("editor", on_group("demo"), PanelLimit::All)))
        .await
        .expect_err("eddie holds demo-en only, not demo-nl");
    let site = eddie
        .dispatch(invite_x(grant(
            "editor",
            on_site("demo-en"),
            PanelLimit::All,
        )))
        .await;

    assert_escalation(&group);
    assert!(
        matches!(&group.data, ErrorData::PermissionDenied { site: Some(site), .. } if site == "demo-nl"),
        "{group:?}"
    );
    site.expect("eddie may give demo-en");
}

#[laravel::test]
async fn ac_rbac_19_what_the_actor_does_not_hold_cannot_be_taken_away() {
    let app = TestApp::fixture(Fixture::Ux).await;
    bob_administers_brand_b(&app).await;
    let eddie = user_id(&app, "eddie");
    let version = current_version(&app, eddie).await;
    let bob = app.as_user("bob");

    let update = bob
        .dispatch(UpdateUser {
            user: eddie,
            base_version: version,
            name: None,
            admin_language: None,
            assignments: Some(vec![grant("viewer", on_group("brand-b"), PanelLimit::All)]),
        })
        .await
        .expect_err("bob cannot take away Editor on demo");
    let deactivate = bob
        .dispatch(DeactivateUser { user: eddie })
        .await
        .expect_err("bob cannot assign Editor on demo");

    assert_escalation(&update);
    assert_escalation(&deactivate);
    assert_eq!(
        assignments_of(&app, "eddie").await,
        [json!(["editor", { "site_group": "demo" }, "all"])]
    );
    assert_eq!(current_version(&app, eddie).await, version);
}

#[laravel::test]
async fn ac_rbac_20_the_generated_invite_command_refuses_bob_an_assignment_outside_his_group() {
    let app = TestApp::fixture(Fixture::Ux).await;
    bob_administers_brand_b(&app).await;

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:user:invite",
            "--as",
            "bob@oxleaf.test",
            "--name",
            "X",
            "--email",
            "x@oxleaf.test",
            "--assignments",
            r#"[{"role":"editor","scope":{"site_group":"demo"},"panels":"all"}]"#,
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 4, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error: serde_json::Value =
        serde_json::from_str(output.stderr.trim_end()).expect("the error as JSON");
    assert_eq!(error["error"]["kind"], "permission_denied", "{output:?}");
    assert_eq!(user_count(&app).await, 8);
}

#[laravel::test]
async fn the_system_actor_assigns_anything_without_escalation() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .as_system()
        .dispatch(invite_x(grant(
            "administrator",
            on_group("demo"),
            PanelLimit::All,
        )))
        .await
        .expect("the system actor is not bound by 12.8");

    let entry = app
        .resolve::<oxleaf::audit::AuditLog>()
        .list(oxleaf::audit::AuditList::default())
        .await
        .expect("a page")
        .items
        .remove(0);
    assert_eq!(entry.actor.kind, oxleaf::audit::ActorKind::System);
    assert_eq!(entry.source, Source::Cli);
    assert_eq!(
        entry.target.map(|target| target.id),
        Some(Some(output.user.as_uuid()))
    );
}

#[laravel::test]
async fn ac_rbac_07_leaf_get_needs_view_on_the_leaf_and_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let get =
        |leaf: &str, site: &str| json!({ "leaf": fixture_id(leaf).to_string(), "site": site });

    let tess = read(&app, "tess", "leaf_get", get("leaf.helloOxleaf", "demo-en")).await;
    let bob = read(&app, "bob", "leaf_get", get("leaf.about", "demo-en")).await;
    let tess_brand_b = read(&app, "tess", "leaf_get", get("leaf.bHome", "brand-b-en")).await;

    let tess = tess.expect("tess views demo-en");
    assert_eq!(tess["leaf"], fixture_id("leaf.helloOxleaf").to_string());
    for (who, result) in [("bob", bob), ("tess on brand-b-en", tess_brand_b)] {
        let error = result.expect_err(who);
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{who}: {error}");
    }
}

#[laravel::test]
async fn ac_rbac_29_an_assignment_of_a_role_no_longer_registered_grants_no_read() {
    let app = mini_note::build().await;
    let rebuilt = TestApp::builder()
        .configure(mini_note::configure_without_edit_only)
        .reuse(&app.store())
        .build()
        .await;

    let ed = read(
        &rebuilt,
        "ed",
        "leaf_get",
        json!({ "leaf": fixture_id("note.first").to_string(), "site": "g-en" }),
    )
    .await;
    let user = read(
        &rebuilt,
        "mia",
        "user_get",
        json!({ "user": fixture_id("user.ed").to_string() }),
    )
    .await
    .expect("mia holds users.manage");

    let error = ed.expect_err("edit-only is no longer registered");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let assignments = user["assignments"].as_array().expect("assignments");
    assert_eq!(assignments.len(), 1, "{user:#}");
    assert_eq!(assignments[0]["role"], "edit-only");
}

/// `CreateLeaf` on `demo-en` as a user: a content type under a parent of the UX fixture.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn create_on_demo_en(
    app: &TestApp,
    user: &str,
    content_type: &str,
    parent: &str,
) -> Result<serde_json::Value, oxleaf::Error> {
    app.as_user(user)
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en", "content_type": content_type,
                "parent": fixture_id(parent).to_string(), "fields": { "title": "New" },
            }),
        )
        .await
}

#[laravel::test]
async fn ac_rbac_27_a_new_leaf_is_evaluated_at_the_place_it_will_take() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let eddie = create_on_demo_en(&app, "eddie", "article", "leaf.news").await;
    let nora_news = create_on_demo_en(&app, "nora", "article", "leaf.news").await;
    let nora_home = create_on_demo_en(&app, "nora", "page", "leaf.home").await;

    eddie.expect("eddie edits on every panel");
    nora_news.expect("an article under News is inside the News panel");
    let error = nora_home.expect_err("a page under Home is outside the News panel");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert!(
        matches!(&error.data, ErrorData::PermissionDenied { site: Some(site), .. } if site == "demo-en"),
        "{error:?}"
    );
}

/// `leaf_get` of a leaf of the UX fixture on `demo-en` as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn read_on_demo_en(
    app: &TestApp,
    user: &str,
    name: &str,
) -> Result<serde_json::Value, oxleaf::Error> {
    app.as_user(user)
        .read_json(
            "leaf_get",
            json!({ "leaf": fixture_id(name).to_string(), "site": "demo-en" }),
        )
        .await
}

/// `UpdateLeaf` of the title of a leaf of the UX fixture on `demo-en` as a user, at the version
/// the user reads.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn title_on_demo_en(
    app: &TestApp,
    user: &str,
    name: &str,
    title: &str,
) -> Result<serde_json::Value, oxleaf::Error> {
    let version = read_on_demo_en(app, user, name)
        .await
        .unwrap_or_else(|error| panic!("{user} reads {name}: {error}"))["version"]
        .clone();
    app.as_user(user)
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": fixture_id(name).to_string(), "site": "demo-en",
                "base_version": version, "fields": { "title": title },
            }),
        )
        .await
}

#[laravel::test]
async fn ac_rbac_09_a_panel_limited_editor_saves_inside_its_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let hello = read_on_demo_en(&app, "nora", "leaf.helloOxleaf").await;
    let about = read_on_demo_en(&app, "nora", "leaf.about").await;
    let written = title_on_demo_en(&app, "nora", "leaf.helloOxleaf", "Hello").await;

    hello.expect("News includes the article");
    let denied = about.expect_err("News does not include About us");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    let saved = written.expect("nora edits in News");
    assert_eq!(saved["leaf"], fixture_id("leaf.helloOxleaf").to_string());
}

#[laravel::test]
async fn ac_rbac_10_view_in_one_panel_and_edit_in_another_are_held_apart() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nora = UserId::from_uuid(fixture_id("user.nora")).expect("never nil");
    let version: Version = serde_json::from_value(
        app.as_user("ada")
            .read_json("user_get", json!({ "user": nora }))
            .await
            .expect("ada reads nora")["version"]
            .clone(),
    )
    .expect("a version");
    app.as_user("ada")
        .dispatch(UpdateUser {
            user: nora,
            base_version: version,
            name: None,
            admin_language: None,
            assignments: Some(vec![
                grant("editor", on_group("demo"), only(&["news"])),
                grant("viewer", on_group("demo"), only(&["pages"])),
            ]),
        })
        .await
        .expect("ada changes nora's assignments");

    let read = read_on_demo_en(&app, "nora", "leaf.about").await;
    let about = title_on_demo_en(&app, "nora", "leaf.about", "About").await;
    let hello = title_on_demo_en(&app, "nora", "leaf.helloOxleaf", "Hello").await;

    read.expect("nora views Pages");
    let denied = about.expect_err("nora only views Pages");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    hello.expect("nora edits in News");
}

/// Whether an answer of `Access` allows.
fn allows(result: &Result<(), oxleaf::Error>) -> bool {
    result.is_ok()
}

#[laravel::test]
async fn ac_rbac_31_extension_capabilities_are_held_as_core_ones_are() {
    use crate::schemas::mini_note_ext::{PAGES_PUBLISH, REPORTS_MANAGE, SECRETS};

    let app = mini_note_ext::build().await;
    let access = access(&app);
    let (mia, pat, ed) = (user(&app, "mia"), user(&app, "pat"), user(&app, "ed"));

    let answers = [
        access.capability(&mia, REPORTS_MANAGE.into(), None).await,
        access.capability(&mia, SECRETS.into(), None).await,
        access.capability(&pat, REPORTS_MANAGE.into(), None).await,
        access
            .capability(&pat, PAGES_PUBLISH.into(), Some("g-en"))
            .await,
        access
            .capability(&pat, PAGES_PUBLISH.into(), Some("g-nl"))
            .await,
        access
            .capability(&ed, PAGES_PUBLISH.into(), Some("g-en"))
            .await,
    ];

    assert_eq!(
        answers.iter().map(allows).collect::<Vec<_>>(),
        [true, true, false, true, true, false]
    );
    assert_denied(answers[2].clone(), "gate.reports.manage", None);
}

#[laravel::test]
async fn ac_rbac_32_a_role_with_an_extension_capability_is_assignable_only_by_its_holder() {
    let app = mini_note_ext::build().await;
    let mia = app.as_user("mia");
    let users = async || {
        read(&app, "mia", "user_list", json!({}))
            .await
            .expect("mia lists the users")["total"]
            .as_u64()
            .expect("a total")
    };
    let before = users().await;

    let admin_all = mia
        .dispatch(invite_x(grant("admin-all", on_group("g"), PanelLimit::All)))
        .await
        .expect_err("admin-all holds gate.pages.publish, which mia does not");
    assert_escalation(&admin_all);
    assert!(
        matches!(&admin_all.data, ErrorData::PermissionDenied { permission: Some(p), .. } if p == "gate.pages.publish"),
        "{admin_all:?}"
    );
    assert_eq!(users().await, before);

    mia.dispatch(invite_x(grant("manager", on_group("g"), PanelLimit::All)))
        .await
        .expect("mia holds everything manager holds");
    assert_eq!(users().await, before + 1);
}

#[laravel::test]
async fn ac_rbac_33_capability_lists_have_the_core_ones_then_the_extension_ones() {
    let app = mini_note_ext::build().await;

    let manager = read(&app, "mia", "role_get", json!({ "role": "manager" }))
        .await
        .expect("mia holds users.manage");
    let mia = session_view(&app, "mia").await;
    let pat = session_view(&app, "pat").await;

    let mut expected: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
    expected.extend(["gate.reports.view", "gate.reports.manage", "gate.secrets"]);
    assert_eq!(manager["capabilities"], json!(expected));
    let held: Vec<&str> = mia["access"]["capabilities"]
        .as_array()
        .expect("capabilities")
        .iter()
        .map(|c| c.as_str().expect("a key"))
        .collect();
    assert!(
        held.ends_with(&["gate.reports.view", "gate.reports.manage", "gate.secrets"]),
        "{held:?}"
    );
    let sites: Vec<(serde_json::Value, serde_json::Value)> = pat["access"]["sites"]
        .as_array()
        .expect("sites")
        .iter()
        .map(|site| (site["site"].clone(), site["capabilities"].clone()))
        .collect();
    assert_eq!(
        sites,
        [
            (json!("g-en"), json!(["gate.pages.publish"])),
            (json!("g-nl"), json!(["gate.pages.publish"])),
        ]
    );
}

#[laravel::test]
async fn ac_rbac_34_unknown_and_malformed_extension_capabilities_stop_the_boot() {
    use crate::schemas::mini_note_ext::{
        GATE_CAPABILITY_UPPER_CASE, GATE_CAPABILITY_WITHOUT_NAMESPACE, Gate, GateWith,
    };

    let failure = async |configure: fn(&mut oxleaf::Oxleaf)| {
        mini_note_ext::builder_with(configure)
            .try_build()
            .await
            .err()
            .expect("the app does not boot")
            .message
    };

    let unknown = failure(|ox| {
        mini_note_ext::configure_with::<Gate>(ox, mini_note_ext::roles_with_unknown_capability());
    })
    .await;
    assert!(
        unknown
            .lines()
            .any(|line| line.contains("unknown capability gate.nope") && line.contains("pub-only")),
        "{unknown}"
    );

    let without = failure(|ox| {
        mini_note_ext::configure_with::<GateWith<GATE_CAPABILITY_WITHOUT_NAMESPACE>>(
            ox,
            mini_note_ext::roles(),
        );
    })
    .await;
    assert!(
        without.contains("capability key reports.view of extension gate is invalid"),
        "{without}"
    );

    let upper = failure(|ox| {
        mini_note_ext::configure_with::<GateWith<GATE_CAPABILITY_UPPER_CASE>>(
            ox,
            mini_note_ext::roles(),
        );
    })
    .await;
    assert!(
        upper.contains("capability key gate.Reports of extension gate is invalid"),
        "{upper}"
    );
}

#[laravel::test]
async fn ac_rbac_35_the_default_administrator_holds_every_extension_capability() {
    use crate::schemas::mini_note_ext::{PAGES_PUBLISH, SECRETS};

    let app = mini_note_ext::builder_with(|ox| {
        let mut roles = mini_note_ext::roles();
        roles.extend(Role::defaults());
        mini_note_ext::configure_with::<mini_note_ext::Gate>(ox, roles);
    })
    .user(SeedUser {
        name: "Al Admin",
        email: "al@oxleaf.test",
        admin_language: "en",
        assignments: vec![("administrator", "g", None)],
    })
    .build()
    .await;
    mini_note::content(&app).await;
    let al = user(&app, "al");

    let administrator = read(&app, "al", "role_get", json!({ "role": "administrator" }))
        .await
        .expect("the administrator holds users.manage");
    let on_g_nl = access(&app)
        .capability(&al, PAGES_PUBLISH.into(), Some("g-nl"))
        .await;
    let secrets = access(&app).capability(&al, SECRETS.into(), None).await;

    let capabilities = administrator["capabilities"]
        .as_array()
        .expect("capabilities");
    for key in [
        "gate.reports.view",
        "gate.reports.manage",
        "gate.pages.publish",
        "gate.secrets",
    ] {
        assert!(
            capabilities.contains(&json!(key)),
            "{key}: {capabilities:?}"
        );
    }
    on_g_nl.expect("the administrator holds gate.pages.publish on g-nl");
    secrets.expect("the administrator holds gate.secrets");
}

#[laravel::test]
async fn ac_rbac_24_translate_allows_a_copy_into_its_site_and_not_into_a_viewed_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let about = fixture_id("leaf.about").to_string();
    let mut versions = Vec::new();
    for site in ["demo-nl", "demo-en"] {
        let detail = app
            .as_user("tess")
            .read_json("leaf_get", json!({ "leaf": about, "site": site }))
            .await
            .unwrap_or_else(|error| panic!("tess reads about on {site}: {error}"));
        versions.push(detail["version"].clone());
    }

    let into_nl = app
        .as_user("tess")
        .dispatch_json(
            "leaf_translate",
            json!({
                "leaf": about, "site": "demo-nl", "source": "demo-en", "base_version": versions[0],
            }),
        )
        .await;
    let into_en = app
        .as_user("tess")
        .dispatch_json(
            "leaf_translate",
            json!({
                "leaf": about, "site": "demo-en", "source": "demo-nl", "base_version": versions[1],
            }),
        )
        .await;

    let into_nl = into_nl.expect("tess holds translate on demo-nl");
    assert_eq!(into_nl["site"], "demo-nl", "{into_nl:#}");
    let error = into_en.expect_err("tess only views demo-en");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
}

#[laravel::test]
async fn ac_rbac_14_install_wide_capabilities_and_trash_empty() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = access(&app);

    let mut answers = Vec::new();
    for (name, capability) in [
        ("eddie", Capability::AssetsUpload),
        ("tess", Capability::AssetsUpload),
        ("tess", Capability::AssetsEdit),
        ("paula", Capability::UsersManage),
        ("ada", Capability::AuditView),
        ("paula", Capability::TrashEmpty),
    ] {
        answers.push(
            access
                .capability(&user(&app, name), capability, None)
                .await
                .is_ok(),
        );
    }

    assert_eq!(answers, [true, false, true, false, true, false]);
}

#[laravel::test]
async fn ac_rbac_23_a_translator_may_not_create_move_delete_enable_or_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let tess = app.as_user("tess");
    let id = |name: &str| app.id(name).to_string();
    let about_version = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.about"), "site": "demo-nl" }),
        )
        .await
        .expect("about")["version"]
        .clone();

    let results = [
        tess.dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-nl",
                "content_type": "article",
                "parent": id("leaf.news"),
                "fields": { "title": "Nieuw" },
            }),
        )
        .await,
        tess.dispatch_json(
            "leaf_move",
            json!({ "leaf": id("leaf.contact"), "parent": id("leaf.services") }),
        )
        .await,
        tess.dispatch_json("leaf_delete", json!({ "leaf": id("leaf.contact") }))
            .await,
        tess.dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.team"), "site": "demo-nl" }),
        )
        .await,
        tess.dispatch_json(
            "leaf_publish",
            json!({ "leaf": id("leaf.about"), "site": "demo-nl", "base_version": about_version }),
        )
        .await,
    ];

    for (index, result) in results.into_iter().enumerate() {
        let error = result.expect_err("denied");
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{index}: {error}");
    }
}

#[laravel::test]
async fn ac_rbac_25_publish_without_delete_publishes_but_cannot_delete() {
    let app = mini_note::build().await;
    let pat = app.as_user("pat");
    let first = app.id("note.first").to_string();
    let version = pat
        .read_json("leaf_get", json!({ "leaf": first, "site": "g-en" }))
        .await
        .expect("note.first")["version"]
        .clone();

    pat.dispatch_json(
        "leaf_publish",
        json!({ "leaf": first, "site": "g-en", "base_version": version }),
    )
    .await
    .expect("pat may publish");
    let error = pat
        .dispatch_json("leaf_delete", json!({ "leaf": first }))
        .await
        .expect_err("pat has no delete");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
}

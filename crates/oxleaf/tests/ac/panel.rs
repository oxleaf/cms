//! PANEL: panels, their options and boot validation, and panel inclusion.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.
//!
//! The ACs that read the UX fixture use "the UX anchors": a `PanelPaths` for the group `demo` built
//! from the fixture's ids (`app.id(…)`); AC-PANEL-20 uses the `PanelPaths` the app provides.

use std::sync::Arc;

use oxleaf::id::LeafId;
use oxleaf::prelude::*;
use oxleaf::schema::{
    ExcludedBranch, LeafPlace, PanelDef, PanelError, PanelKind, PanelPaths, PanelRoot,
    SchemaDescription, SchemaError,
};
use oxleaf::site::SiteRegistry;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::kitchen::{Kitchen, Level, Person, Tag};
use crate::schemas::{self, titled};

/// `Kitchen` with panels in the group `main`: one `panels` call per section, in order.
fn kitchen_with_sections(
    sections: Vec<(&'static str, Vec<Panel>)>,
) -> impl Fn(&mut Oxleaf) + Send + Sync + 'static {
    move |ox| {
        ox.content_type::<Kitchen>();
        ox.content_type::<Person>();
        schemas::main_group_with(ox, |group| {
            for (heading, panels) in &sections {
                group.panels(*heading, panels.clone());
            }
        });
    }
}

/// `Kitchen` with the panels under the heading "Content" in the group `main`.
fn kitchen_with(
    panels: impl IntoIterator<Item = Panel>,
) -> impl Fn(&mut Oxleaf) + Send + Sync + 'static {
    kitchen_with_sections(vec![("Content", panels.into_iter().collect())])
}

/// Boots an app with the registration and returns its description.
async fn describe(
    configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static,
) -> Arc<SchemaDescription> {
    let app = TestApp::builder().configure(configure).build().await;
    app.resolve::<SchemaDescription>()
}

/// The schema errors of an app with the registration, which must not boot.
async fn schema_errors(
    configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static,
) -> Vec<SchemaError> {
    let failure = TestApp::builder()
        .configure(configure)
        .try_build()
        .await
        .err()
        .expect("the app does not boot");
    assert!(
        failure
            .message
            .contains("oxleaf: the content model is invalid:"),
        "{}",
        failure.message
    );
    failure.schema_errors
}

/// The panel error of the panel `panel` in the group `main`.
fn panel_error(panel: &str, reason: PanelError) -> SchemaError {
    SchemaError::Panel {
        site_group: "main".to_owned(),
        panel: panel.to_owned(),
        reason,
    }
}

/// The panel of AC-PANEL-03: a list of the people under `/_data`, with no other option.
fn people() -> Panel {
    Panel::list("People")
        .from("/_data")
        .content_type::<Person>()
}

fn leaf(n: u8) -> LeafId {
    format!("00000000-0000-4000-8000-0000000000{n:02}")
        .parse()
        .expect("a leaf id")
}

/// A `PanelPaths` that finds a leaf at the paths it maps, in the group `main` only.
struct Paths(Vec<(&'static str, LeafId)>);

impl PanelPaths for Paths {
    fn leaf_at(&self, site_group: &str, path: &str) -> Option<LeafId> {
        if site_group != "main" {
            return None;
        }
        self.0
            .iter()
            .find(|(mapped, _)| *mapped == path)
            .map(|(_, leaf)| *leaf)
    }
}

/// A `PanelPaths` that finds the same leaf at every path of every group.
struct Everywhere(LeafId);

impl PanelPaths for Everywhere {
    fn leaf_at(&self, _site_group: &str, _path: &str) -> Option<LeafId> {
        Some(self.0)
    }
}

fn handles<'a>(panels: &[&'a PanelDef]) -> Vec<&'a str> {
    panels.iter().map(|panel| panel.handle.as_str()).collect()
}

/// The UX fixture: its app, its description and the leaf of a symbolic name.
struct Ux {
    app: TestApp,
    description: Arc<SchemaDescription>,
}

impl Ux {
    async fn new() -> Self {
        let app = TestApp::fixture(Fixture::Ux).await;
        let description = app.resolve::<SchemaDescription>();
        Self { app, description }
    }

    fn leaf(&self, name: &str) -> LeafId {
        LeafId::from_uuid(self.app.id(name)).expect("a fixture id is never nil")
    }

    /// "The UX anchors": `/`, `/news`, `/categories`, `/_data/main-menu` and `/_data/settings`
    /// of the group `demo`, and nothing else.
    fn anchors(&self) -> UxPaths {
        UxPaths(vec![
            ("/", self.leaf("leaf.home")),
            ("/news", self.leaf("leaf.news")),
            ("/categories", self.leaf("leaf.categories")),
            ("/_data/main-menu", self.leaf("leaf.mainMenu")),
            ("/_data/settings", self.leaf("leaf.settings")),
        ])
    }

    /// The ancestors of a fixture leaf, the parent first.
    fn ancestors(&self, names: &[&str]) -> Vec<LeafId> {
        names.iter().map(|name| self.leaf(name)).collect()
    }
}

/// A `PanelPaths` for the group `demo` only.
struct UxPaths(Vec<(&'static str, LeafId)>);

impl PanelPaths for UxPaths {
    fn leaf_at(&self, site_group: &str, path: &str) -> Option<LeafId> {
        if site_group != "demo" {
            return None;
        }
        self.0
            .iter()
            .find(|(mapped, _)| *mapped == path)
            .map(|(_, leaf)| *leaf)
    }
}

/// The place of a leaf under `/_data`.
fn data_place(id: LeafId, content_type: &str) -> LeafPlace<'_> {
    LeafPlace {
        id,
        content_type,
        ancestors: &[],
        under_data: true,
    }
}

#[laravel::test]
async fn ac_panel_01_the_ux_fixture_declares_its_sections_and_panels() {
    let ux = Ux::new().await;
    let json = ux.description.to_value();
    let groups = json["panels"].as_array().expect("panels");
    let sections = |group: &str| -> Vec<Value> {
        groups
            .iter()
            .find(|entry| entry["site_group"] == group)
            .unwrap_or_else(|| panic!("no group {group}"))["sections"]
            .as_array()
            .expect("sections")
            .clone()
    };
    let panel_handles = |section: &Value| -> Vec<String> {
        section["panels"]
            .as_array()
            .expect("panels")
            .iter()
            .map(|panel| panel["handle"].as_str().expect("a handle").to_owned())
            .collect()
    };
    let options = |panel: &Value| {
        json!({
            "kind": panel["kind"], "from": panel["from"], "content_type": panel["content_type"],
            "sort": panel["sort"], "columns": panel["columns"], "exclude": panel["exclude"],
            "leaf": panel["leaf"],
        })
    };

    let demo = sections("demo");
    assert_eq!(demo.len(), 2);
    assert_eq!(demo[0]["heading"], json!({ "en": "Content" }));
    assert_eq!(panel_handles(&demo[0]), ["pages", "news"]);
    assert_eq!(
        options(&demo[0]["panels"][0]),
        json!({ "kind": "tree", "from": "/", "content_type": null, "sort": null, "columns": [],
                "exclude": ["/news", "/categories"], "leaf": null })
    );
    assert_eq!(
        options(&demo[0]["panels"][1]),
        json!({ "kind": "list", "from": "/news", "content_type": "article",
                "sort": "-published_at", "columns": ["title", "status", "published_at", "category"],
                "exclude": [], "leaf": null })
    );
    assert_eq!(demo[1]["heading"], json!({ "en": "Data" }));
    assert_eq!(
        panel_handles(&demo[1]),
        ["categories", "main-menu", "settings"]
    );
    assert_eq!(
        options(&demo[1]["panels"][0]),
        json!({ "kind": "list", "from": "/categories", "content_type": "category",
                "sort": "title", "columns": ["title", "status"], "exclude": [], "leaf": null })
    );
    assert_eq!(
        options(&demo[1]["panels"][1]),
        json!({ "kind": "single", "from": null, "content_type": null, "sort": null,
                "columns": [], "exclude": [], "leaf": "/_data/main-menu" })
    );
    assert_eq!(
        options(&demo[1]["panels"][2]),
        json!({ "kind": "single", "from": null, "content_type": null, "sort": null,
                "columns": [], "exclude": [], "leaf": "/_data/settings" })
    );

    let brand_b = sections("brand-b");
    assert_eq!(brand_b.len(), 1);
    assert_eq!(brand_b[0]["heading"], json!({ "en": "Content" }));
    assert_eq!(panel_handles(&brand_b[0]), ["pages", "news", "settings"]);
}

#[laravel::test]
async fn ac_panel_02_a_panel_handle_comes_from_its_english_name() {
    let ux = Ux::new().await;
    let panels = ux.description.panels("demo");

    let main_menu = panels
        .iter()
        .find(|panel| {
            panel.kind == PanelKind::Single && panel.leaf.as_deref() == Some("/_data/main-menu")
        })
        .expect("the panel declared as Panel::single(\"Main menu\")");
    assert_eq!(main_menu.handle, "main-menu");
    assert_eq!(main_menu.label.to_value()["en"], "Main menu");
    let news = panels
        .iter()
        .find(|panel| panel.handle == "news")
        .expect("the panel news");
    assert_eq!(
        news.label.to_value(),
        json!({ "en": "News", "nl": "Nieuws" })
    );
}

#[laravel::test]
async fn ac_panel_04_the_news_panel_sorts_and_filters_by_its_columns() {
    let ux = Ux::new().await;
    let news = ux
        .description
        .panels("demo")
        .iter()
        .find(|panel| panel.handle == "news")
        .expect("the panel news");

    assert_eq!(
        news.sortable_columns(&ux.description),
        ["title", "published_at", "category"]
    );
    let filters: Vec<&str> = news
        .filter_fields(&ux.description)
        .iter()
        .map(|field| field.handle.as_str())
        .collect();
    assert_eq!(filters, ["category"]);
}

#[laravel::test]
async fn ac_panel_13_a_single_includes_its_leaf_and_the_tree_its_root() {
    let ux = Ux::new().await;
    let anchors = ux.anchors();
    let settings = data_place(ux.leaf("leaf.settings"), "settings");
    let home = place(ux.leaf("leaf.home"), "page", &[]);

    assert_eq!(
        handles(&ux.description.panels_including("demo", &settings, &anchors)),
        ["settings"]
    );
    assert_eq!(
        handles(&ux.description.panels_including("demo", &home, &anchors)),
        ["pages"]
    );
}

#[laravel::test]
async fn ac_panel_14_a_list_includes_the_children_of_its_root_with_its_content_type() {
    let ux = Ux::new().await;
    let anchors = ux.anchors();
    let resolved = ux
        .description
        .resolve_panel("demo", "news", &anchors)
        .expect("the panel news");
    let under_news = ux.ancestors(&["leaf.news", "leaf.home"]);
    let under_home = ux.ancestors(&["leaf.home"]);
    let under_hello = ux.ancestors(&["leaf.helloOxleaf", "leaf.news", "leaf.home"]);
    let hello = place(ux.leaf("leaf.helloOxleaf"), "article", &under_news);
    let news = place(ux.leaf("leaf.news"), "page", &under_home);
    let page_under_news = place(LeafId::new(), "page", &under_news);
    let article_under_hello = place(LeafId::new(), "article", &under_hello);

    let includes = |leaf: &LeafPlace<'_>| {
        ux.description
            .panel_includes("demo", "news", &resolved, leaf)
    };
    assert_eq!(
        [
            includes(&hello),
            includes(&news),
            includes(&page_under_news),
            includes(&article_under_hello)
        ],
        [true, false, false, false]
    );
}

#[laravel::test]
async fn ac_panel_15_the_pages_tree_leaves_out_the_children_of_its_excluded_leaves() {
    let ux = Ux::new().await;
    let anchors = ux.anchors();
    let resolved = ux
        .description
        .resolve_panel("demo", "pages", &anchors)
        .expect("the panel pages");
    let under_home = ux.ancestors(&["leaf.home"]);
    let under_about = ux.ancestors(&["leaf.about", "leaf.home"]);
    let under_news = ux.ancestors(&["leaf.news", "leaf.home"]);
    let under_categories = ux.ancestors(&["leaf.categories", "leaf.home"]);
    let places = [
        place(ux.leaf("leaf.home"), "page", &[]),
        place(ux.leaf("leaf.team"), "page", &under_about),
        place(ux.leaf("leaf.news"), "page", &under_home),
        place(ux.leaf("leaf.helloOxleaf"), "article", &under_news),
        place(ux.leaf("leaf.catProduct"), "category", &under_categories),
        data_place(ux.leaf("leaf.mainMenu"), "menu"),
    ];

    let results: Vec<bool> = places
        .iter()
        .map(|leaf| {
            ux.description
                .panel_includes("demo", "pages", &resolved, leaf)
        })
        .collect();
    assert_eq!(results, [true, true, true, false, false, false]);
}

#[laravel::test]
async fn ac_panel_16_a_leaf_belongs_to_the_first_panel_that_includes_it() {
    let ux = Ux::new().await;
    let anchors = ux.anchors();
    let under_home = ux.ancestors(&["leaf.home"]);
    let under_news = ux.ancestors(&["leaf.news", "leaf.home"]);
    let under_categories = ux.ancestors(&["leaf.categories", "leaf.home"]);
    let under_hello = ux.ancestors(&["leaf.helloOxleaf", "leaf.news", "leaf.home"]);
    let first = |leaf: &LeafPlace<'_>| {
        ux.description
            .panels_including("demo", leaf, &anchors)
            .first()
            .map(|panel| panel.handle.clone())
    };

    assert_eq!(
        first(&place(ux.leaf("leaf.news"), "page", &under_home)).as_deref(),
        Some("pages")
    );
    assert_eq!(
        first(&place(ux.leaf("leaf.helloOxleaf"), "article", &under_news)).as_deref(),
        Some("news")
    );
    assert_eq!(
        first(&place(
            ux.leaf("leaf.catProduct"),
            "category",
            &under_categories
        ))
        .as_deref(),
        Some("categories")
    );
    assert_eq!(
        first(&data_place(ux.leaf("leaf.mainMenu"), "menu")).as_deref(),
        Some("main-menu")
    );
    let page_under_hello = place(LeafId::new(), "page", &under_hello);
    assert!(
        ux.description
            .panels_including("demo", &page_under_hello, &anchors)
            .is_empty()
    );
}

#[laravel::test]
async fn ac_panel_17_a_panel_whose_root_does_not_resolve_includes_nothing() {
    let ux = Ux::new().await;
    let only_home = UxPaths(vec![("/", ux.leaf("leaf.home"))]);
    let under_news = ux.ancestors(&["leaf.news", "leaf.home"]);
    let hello = place(ux.leaf("leaf.helloOxleaf"), "article", &under_news);

    let resolved = ux
        .description
        .resolve_panel("demo", "news", &only_home)
        .expect("the panel news");

    assert_eq!(resolved.root, None);
    assert!(
        !ux.description
            .panel_includes("demo", "news", &resolved, &hello)
    );
}

#[laravel::test]
async fn ac_panel_19_the_pages_tree_resolves_its_root_and_its_excluded_branches() {
    let ux = Ux::new().await;

    let resolved = ux
        .description
        .resolve_panel("demo", "pages", &ux.anchors())
        .expect("the panel pages");

    assert_eq!(resolved.root, Some(PanelRoot::Leaf(ux.leaf("leaf.home"))));
    assert_eq!(
        resolved.excluded,
        [
            ExcludedBranch {
                leaf: ux.leaf("leaf.news"),
                children_panel: Some("news".to_owned()),
            },
            ExcludedBranch {
                leaf: ux.leaf("leaf.categories"),
                children_panel: Some("categories".to_owned()),
            },
        ]
    );
}

/// The ancestors of a leaf of the UX fixture as the stored tree has them now, the parent first.
async fn stored_ancestors(ux: &Ux, leaf: LeafId) -> Vec<LeafId> {
    let mut ancestors: Vec<LeafId> = ux
        .app
        .storage()
        .ancestors(leaf, "demo-en")
        .await
        .expect("a read")
        .into_iter()
        .map(|summary| summary.id)
        .collect();
    ancestors.reverse();
    ancestors
}

/// The handles of the panels of group `demo` that include a leaf of the UX fixture, with the
/// `PanelPaths` the app provides, read in a transaction of the app's storage.
async fn including_now(ux: &Ux, leaf: LeafId, content_type: &str) -> Vec<String> {
    let ancestors = stored_ancestors(ux, leaf).await;
    let place = LeafPlace {
        id: leaf,
        content_type,
        ancestors: &ancestors,
        under_data: false,
    };
    let mut tx = ux.app.storage().begin().await.expect("a transaction");
    let paths = oxleaf::site::tree::panel_paths(&mut tx, "demo")
        .await
        .expect("the panel paths");
    tx.rollback().await.expect("rolls back");
    handles(&ux.description.panels_including("demo", &place, &paths))
        .into_iter()
        .map(str::to_owned)
        .collect()
}

#[laravel::test]
async fn ac_panel_20_the_panel_paths_of_the_app_resolve_on_the_first_site_when_read() {
    let ux = Ux::new().await;

    let hello = including_now(&ux, ux.leaf("leaf.helloOxleaf"), "article").await;
    ux.app
        .as_user("paula")
        .dispatch_json(
            "leaf_move",
            json!({ "leaf": ux.leaf("leaf.team"), "parent": ux.leaf("leaf.home") }),
        )
        .await
        .expect("paula moves team under home");
    let team = including_now(&ux, ux.leaf("leaf.team"), "page").await;

    assert_eq!(hello, ["news"]);
    assert_eq!(
        stored_ancestors(&ux, ux.leaf("leaf.team")).await,
        [ux.leaf("leaf.home")]
    );
    assert_eq!(team, ["pages"]);
}

#[laravel::test]
async fn ac_panel_03_a_list_panel_gets_its_handle_and_the_defaults() {
    let description = describe(kitchen_with([people()])).await;

    let panels = description.panels("main");
    assert_eq!(panels.len(), 1, "{panels:?}");
    let panel = &panels[0];
    assert_eq!(panel.handle, "people");
    assert_eq!(panel.kind, PanelKind::List);
    assert_eq!(panel.sort.as_deref(), Some("title"));
    assert_eq!(panel.columns, ["title", "status"]);
    assert!(panel.exclude.is_empty(), "{panel:?}");
    assert_eq!(panel.leaf, None);

    // The same in the canonical JSON form.
    let json = description.to_value();
    assert_eq!(
        json["panels"],
        json!([{
            "site_group": "main",
            "sections": [{
                "heading": { "en": "Content" },
                "panels": [{
                    "handle": "people",
                    "kind": "list",
                    "label": { "en": "People" },
                    "from": "/_data",
                    "content_type": "person",
                    "sort": "title",
                    "columns": ["title", "status"],
                    "exclude": [],
                    "leaf": null
                }]
            }]
        }])
    );
}

#[laravel::test]
async fn ac_panel_05_two_panels_with_one_handle_stop_the_boot() {
    // Twice in one section, and once in each of two sections: a handle is unique in its group.
    let in_one_section = kitchen_with([people(), people()]);
    let in_two_sections =
        kitchen_with_sections(vec![("Content", vec![people()]), ("Data", vec![people()])]);

    let expected = [panel_error("people", PanelError::DuplicateHandle)];
    assert_eq!(schema_errors(in_one_section).await, expected);
    assert_eq!(schema_errors(in_two_sections).await, expected);
}

#[laravel::test]
async fn ac_panel_06_a_list_panel_without_a_content_type_stops_the_boot() {
    let errors = schema_errors(kitchen_with([Panel::list("Dishes").from("/")])).await;

    assert_eq!(
        errors,
        [panel_error(
            "dishes",
            PanelError::MissingOption("content_type")
        )]
    );
}

#[laravel::test]
async fn ac_panel_07_an_option_of_another_kind_stops_the_boot() {
    let errors = schema_errors(kitchen_with([Panel::list("Dishes")
        .from("/")
        .content_type::<Kitchen>()
        .exclude(["/a"])]))
    .await;

    assert_eq!(
        errors,
        [panel_error(
            "dishes",
            PanelError::OptionNotAllowed("exclude")
        )]
    );
}

#[laravel::test]
async fn ac_panel_08_a_sort_key_must_be_title_or_an_indexed_field() {
    let dishes = || Panel::list("Dishes").from("/").content_type::<Kitchen>();

    let errors = schema_errors(kitchen_with([dishes().sort_by("-notes")])).await;
    assert_eq!(
        errors,
        [panel_error(
            "dishes",
            PanelError::SortNotAllowed("notes".to_owned())
        )]
    );

    let description = describe(kitchen_with([dishes().sort_by("-starts_at")])).await;
    assert_eq!(
        description.panels("main")[0].sort.as_deref(),
        Some("-starts_at")
    );
}

#[laravel::test]
async fn ac_panel_09_columns_must_be_known_allowed_and_once() {
    for (columns, reason) in [
        (
            ["title", "nope"],
            PanelError::UnknownColumn("nope".to_owned()),
        ),
        (
            ["title", "blocks"],
            PanelError::ColumnNotAllowed("blocks".to_owned()),
        ),
        (
            ["title", "title"],
            PanelError::DuplicateColumn("title".to_owned()),
        ),
    ] {
        let errors = schema_errors(kitchen_with([Panel::list("Dishes")
            .from("/")
            .content_type::<Kitchen>()
            .columns(columns)]))
        .await;

        assert_eq!(errors, [panel_error("dishes", reason)], "{columns:?}");
    }
}

#[laravel::test]
async fn ac_panel_10_data_is_only_the_root_of_a_list_panel() {
    for (panel, handle) in [
        (Panel::tree("Data").from("/_data"), "data"),
        (Panel::single("Data").leaf("/_data"), "data"),
        (Panel::tree("All").from("/").exclude(["/_data"]), "all"),
    ] {
        let errors = schema_errors(kitchen_with([panel.clone()])).await;

        assert_eq!(
            errors,
            [panel_error(handle, PanelError::DataRootNotAllowed)],
            "{panel:?}"
        );
    }
}

#[laravel::test]
async fn ac_panel_11_paths_must_be_path_literals_and_excluded_paths_below_from() {
    for (panel, handle, reason) in [
        (
            Panel::tree("A").from("news"),
            "a",
            PanelError::InvalidPath("news".to_owned()),
        ),
        (
            Panel::tree("B").from("/news/"),
            "b",
            PanelError::InvalidPath("/news/".to_owned()),
        ),
        (
            Panel::tree("C").from("/a").exclude(["/b/c"]),
            "c",
            PanelError::ExcludeOutsideFrom("/b/c".to_owned()),
        ),
    ] {
        let errors = schema_errors(kitchen_with([panel.clone()])).await;

        assert_eq!(errors, [panel_error(handle, reason)], "{panel:?}");
    }
}

#[laravel::test]
async fn ac_panel_12_a_list_under_data_lists_non_routable_leaves_only() {
    let dishes = Panel::list("Dishes")
        .from("/_data")
        .content_type::<Kitchen>();
    assert_eq!(
        schema_errors(kitchen_with([dishes])).await,
        [panel_error("dishes", PanelError::RoutabilityMismatch)]
    );

    // Owned child leaves: a non-routable type may be listed under a page.
    let people = Panel::list("People")
        .from("/people")
        .content_type::<Person>();
    TestApp::builder()
        .configure(kitchen_with([people]))
        .try_build()
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.message));
}

#[laravel::test]
async fn ac_panel_18_a_list_under_data_includes_the_leaves_directly_under_it() {
    let description = describe(kitchen_with([people()])).await;
    let other_person = [leaf(2)];

    // Any `PanelPaths`: the root of a list under `/_data` is the system node, whatever the paths
    // resolve to.
    for paths in [&Paths(Vec::new()) as &dyn PanelPaths, &Everywhere(leaf(9))] {
        let resolved = description
            .resolve_panel("main", "people", paths)
            .expect("the panel exists");
        assert_eq!(resolved.root, Some(PanelRoot::Data));

        let includes =
            |place: LeafPlace<'_>| description.panel_includes("main", "people", &resolved, &place);
        let results = [
            includes(LeafPlace {
                id: leaf(1),
                content_type: "person",
                ancestors: &[],
                under_data: true,
            }),
            includes(LeafPlace {
                id: leaf(1),
                content_type: "person",
                ancestors: &other_person,
                under_data: true,
            }),
            includes(LeafPlace {
                id: leaf(3),
                content_type: "kitchen",
                ancestors: &[],
                under_data: false,
            }),
        ];

        assert_eq!(results, [true, false, false]);
    }
}

/// The derive macros work inside `crates/oxleaf`. The UX fixture's registration is declared with
/// them in `oxleaf::testing::ux`; this test compiles it and boots an app from it.
#[laravel::test]
async fn the_ux_registration_boots() {
    let app = TestApp::builder()
        .configure(oxleaf::testing::ux::configure)
        .env(
            "OXLEAF_SITE_BRAND_B_EN_URL",
            "http://brand-b.localhost:8000",
        )
        .try_build()
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.message));

    let description = app.resolve::<SchemaDescription>();
    let content_types: Vec<&str> = description
        .content_types()
        .iter()
        .map(|def| def.handle.as_str())
        .collect();
    assert_eq!(
        content_types,
        ["article", "category", "menu", "page", "settings"]
    );
    let registry = app.resolve::<SiteRegistry>();
    let sites: Vec<&str> = registry.sites().map(|site| site.handle()).collect();
    assert_eq!(sites, ["demo-en", "demo-nl", "brand-b-en"]);
}

#[laravel::test]
async fn the_sections_keep_the_order_of_the_panels_calls() {
    let description = describe(kitchen_with_sections(vec![
        (
            "Content",
            vec![
                Panel::tree(Label::new("Kitchens").with("nl", "Keukens")).from("/"),
                Panel::single("Home").leaf("/"),
            ],
        ),
        ("Data", vec![people().handle("crew")]),
    ]))
    .await;

    let sections = description.panel_sections("main");
    let headings: Vec<&str> = sections
        .iter()
        .map(|section| section.heading.en())
        .collect();
    assert_eq!(headings, ["Content", "Data"]);
    let panels: Vec<&str> = description
        .panels("main")
        .iter()
        .map(|panel| panel.handle.as_str())
        .collect();
    assert_eq!(panels, ["kitchens", "home", "crew"]);
    assert_eq!(
        description.panels("main")[0].label.to_value(),
        json!({ "en": "Kitchens", "nl": "Keukens" })
    );
    // A tree and a single panel have no sort and no columns.
    assert_eq!(
        description.to_value()["panels"][0]["sections"][0]["panels"][1],
        json!({
            "handle": "home", "kind": "single", "label": { "en": "Home" }, "from": null,
            "content_type": null, "sort": null, "columns": [], "exclude": [], "leaf": "/"
        })
    );
    assert!(description.panels("no-such-group").is_empty());

    // The panels read back from the canonical JSON.
    let read = SchemaDescription::from_json(&description.to_json()).expect("the JSON reads");
    assert_eq!(read.to_json(), description.to_json());
}

#[laravel::test]
async fn a_site_group_without_panels_has_no_sections() {
    let description = describe(crate::schemas::kitchen::configure).await;

    assert_eq!(
        description.to_value()["panels"],
        json!([{ "site_group": "main", "sections": [] }])
    );
}

#[laravel::test]
async fn a_panel_handle_is_unique_within_its_group_only() {
    let configure = |ox: &mut Oxleaf| {
        ox.content_type::<Kitchen>();
        ox.content_type::<Person>();
        schemas::main_group_with(ox, |group| {
            group.panels("Data", [people()]);
        });
        ox.site_group("other", |group| {
            group.site("other-en", |site| site.locale("en"));
            group.panels("Data", [people()]);
        });
    };

    let description = describe(configure).await;

    assert_eq!(description.panels("main")[0].handle, "people");
    assert_eq!(description.panels("other")[0].handle, "people");
}

#[laravel::test]
async fn options_must_belong_to_the_kind_and_required_ones_be_given() {
    let cases = [
        (
            Panel::single("A")
                .from("/")
                .content_type::<Kitchen>()
                .sort_by("title")
                .columns(["title"])
                .exclude(["/x"]),
            vec![
                PanelError::MissingOption("leaf"),
                PanelError::OptionNotAllowed("from"),
                PanelError::OptionNotAllowed("content_type"),
                PanelError::OptionNotAllowed("sort_by"),
                PanelError::OptionNotAllowed("columns"),
                PanelError::OptionNotAllowed("exclude"),
            ],
        ),
        (
            Panel::tree("A")
                .content_type::<Kitchen>()
                .sort_by("title")
                .columns(["title"])
                .leaf("/"),
            vec![
                PanelError::MissingOption("from"),
                PanelError::OptionNotAllowed("content_type"),
                PanelError::OptionNotAllowed("sort_by"),
                PanelError::OptionNotAllowed("columns"),
                PanelError::OptionNotAllowed("leaf"),
            ],
        ),
        (
            Panel::list("A").leaf("/x"),
            vec![
                PanelError::MissingOption("from"),
                PanelError::MissingOption("content_type"),
                PanelError::OptionNotAllowed("leaf"),
            ],
        ),
    ];

    for (panel, reasons) in cases {
        let errors = schema_errors(kitchen_with([panel.clone()])).await;

        let expected: Vec<SchemaError> = reasons
            .into_iter()
            .map(|reason| panel_error("a", reason))
            .collect();
        assert_eq!(errors, expected, "{panel:?}");
    }
}

#[laravel::test]
async fn a_panel_without_a_valid_handle_is_named_by_its_english_name() {
    let errors = schema_errors(kitchen_with([
        Panel::single("123").leaf("/a"),
        Panel::single(Label::new("Main menu").with("nl", "Hoofdmenu"))
            .handle("Main_Menu")
            .leaf("/b"),
        Panel::single("!!!").leaf("/c"),
    ]))
    .await;

    assert_eq!(
        errors,
        [
            panel_error("123", PanelError::InvalidHandle),
            panel_error("Main menu", PanelError::InvalidHandle),
            panel_error("!!!", PanelError::InvalidHandle),
        ]
    );
}

#[laravel::test]
async fn a_list_panel_needs_a_registered_content_type() {
    let errors = schema_errors(kitchen_with([Panel::list("Books")
        .from("/books")
        .content_type::<titled::Book>()
        .sort_by("-nope")
        .columns(["nope"])]))
    .await;

    // Without the content type, its columns and sort key are not checked.
    assert_eq!(
        errors,
        [panel_error(
            "books",
            PanelError::UnknownContentType("book".to_owned())
        )]
    );
}

#[laravel::test]
async fn sort_keys_and_columns_follow_the_field_types_of_section_8_2() {
    let dishes = || Panel::list("Dishes").from("/").content_type::<Kitchen>();

    // Every column type, `status`, and the ascending and descending title.
    let description = describe(kitchen_with([
        dishes()
            .handle("all-columns")
            .columns([
                "status",
                "title",
                "notes",
                "minutes",
                "ratio",
                "flag",
                "starts_at",
                "day",
                "contact",
                "mode",
                "level",
                "tags",
                "owner",
                "any",
            ])
            .sort_by("starts_at"),
        dishes().handle("by-title").sort_by("-title"),
    ]))
    .await;
    assert_eq!(description.panels("main").len(), 2);

    for (column, reason) in [
        (
            "friends",
            PanelError::ColumnNotAllowed("friends".to_owned()),
        ),
        ("cover", PanelError::ColumnNotAllowed("cover".to_owned())),
        (
            "gallery",
            PanelError::ColumnNotAllowed("gallery".to_owned()),
        ),
        ("cta", PanelError::ColumnNotAllowed("cta".to_owned())),
        ("body", PanelError::ColumnNotAllowed("body".to_owned())),
        ("meta", PanelError::ColumnNotAllowed("meta".to_owned())),
        ("rows", PanelError::ColumnNotAllowed("rows".to_owned())),
        ("keywords", PanelError::UnknownColumn("keywords".to_owned())),
    ] {
        let errors = schema_errors(kitchen_with([dishes().columns(["title", column])])).await;
        assert_eq!(errors, [panel_error("dishes", reason)], "{column}");
    }

    for (key, field) in [
        ("minutes", "minutes"),
        ("-status", "status"),
        ("-", ""),
        ("--title", "-title"),
    ] {
        let errors = schema_errors(kitchen_with([dishes().sort_by(key)])).await;
        assert_eq!(
            errors,
            [panel_error(
                "dishes",
                PanelError::SortNotAllowed(field.to_owned())
            )],
            "{key}"
        );
    }
}

#[laravel::test]
async fn the_errors_of_one_panel_and_of_several_panels_keep_their_order() {
    let errors = schema_errors(kitchen_with_sections(vec![
        (
            "Content",
            vec![
                Panel::tree("Tree")
                    .from("/a")
                    .exclude(["/b", "bad", "/_data", "/a/ok", "/a"]),
                Panel::list("List")
                    .from("/_data")
                    .content_type::<Kitchen>()
                    .columns(["nope", "blocks", "nope"])
                    .sort_by("notes"),
            ],
        ),
        ("Data", vec![Panel::single("Tree").leaf("/_data")]),
    ]))
    .await;

    assert_eq!(
        errors,
        [
            panel_error("tree", PanelError::InvalidPath("bad".to_owned())),
            panel_error("tree", PanelError::DataRootNotAllowed),
            panel_error("tree", PanelError::ExcludeOutsideFrom("/b".to_owned())),
            panel_error("tree", PanelError::ExcludeOutsideFrom("/a".to_owned())),
            panel_error("list", PanelError::RoutabilityMismatch),
            panel_error("list", PanelError::UnknownColumn("nope".to_owned())),
            panel_error("list", PanelError::ColumnNotAllowed("blocks".to_owned())),
            panel_error("list", PanelError::DuplicateColumn("nope".to_owned())),
            panel_error("list", PanelError::SortNotAllowed("notes".to_owned())),
            panel_error("tree", PanelError::DuplicateHandle),
            panel_error("tree", PanelError::DataRootNotAllowed),
        ]
    );
}

#[laravel::test]
async fn panel_errors_come_after_the_content_model_errors_and_are_one_line_each() {
    // Kitchen without `Person`: its relation fields name an unregistered type, and so does the
    // panel.
    let configure = |ox: &mut Oxleaf| {
        ox.content_type::<Kitchen>();
        schemas::main_group_with(ox, |group| {
            group.panels("Data", [people()]);
        });
    };
    let failure = TestApp::builder()
        .configure(configure)
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    let last = failure.schema_errors.last().expect("errors");
    assert_eq!(
        *last,
        panel_error(
            "people",
            PanelError::UnknownContentType("person".to_owned())
        )
    );
    assert!(
        failure.schema_errors[..failure.schema_errors.len() - 1]
            .iter()
            .all(|error| matches!(error, SchemaError::UnknownRelationTarget { .. })),
        "{:?}",
        failure.schema_errors
    );
    assert!(
        failure.message.lines().any(|line| line
            == "the panel `people` of the site group `main`: `person` is not a registered content type"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn the_panels_of_a_loaded_description_come_from_the_registration() {
    // `load_description` replaces the types, and the registration's panels are validated
    // against the loaded types.
    let json = describe(crate::schemas::kitchen::configure).await.to_json();
    let loaded_json = json.clone();
    let configure = move |ox: &mut Oxleaf| {
        ox.load_description(&loaded_json);
        schemas::main_group_with(ox, |group| {
            group.panels("Data", [people()]);
        });
    };

    let description = describe(configure).await;

    assert_eq!(description.panels("main")[0].handle, "people");
    assert_eq!(
        description.panels("main")[0].content_type.as_deref(),
        Some("person")
    );

    let unknown_json = json.clone();
    let errors = schema_errors(move |ox: &mut Oxleaf| {
        ox.load_description(&unknown_json);
        schemas::main_group_with(ox, |group| {
            group.panels(
                "Data",
                [Panel::list("Books")
                    .from("/books")
                    .content_type::<titled::Book>()],
            );
        });
    })
    .await;
    assert_eq!(
        errors,
        [panel_error(
            "books",
            PanelError::UnknownContentType("book".to_owned())
        )]
    );
}

/// A content type with indexed fields of every kind a list panel treats differently.
#[derive(ContentType)]
pub struct Listing {
    #[indexed]
    pub title: String,
    #[indexed]
    pub level: Option<Level>,
    #[indexed]
    pub owner: Option<Rel<Person>>,
    #[indexed]
    pub tags: Vec<Tag>,
    pub flag: bool,
    #[indexed]
    pub minutes: Option<i64>,
    pub mode: Option<Level>,
}

#[laravel::test]
async fn sortable_columns_and_filter_fields_follow_the_columns() {
    let configure = |ox: &mut Oxleaf| {
        ox.content_type::<Listing>();
        ox.content_type::<Person>();
        schemas::main_group_with(ox, |group| {
            group.panels(
                "Content",
                [
                    Panel::list("Listings")
                        .from("/")
                        .content_type::<Listing>()
                        .columns([
                            "status", "minutes", "tags", "level", "flag", "owner", "mode", "title",
                        ]),
                    Panel::list("Plain").from("/").content_type::<Listing>(),
                    Panel::tree("Tree").from("/"),
                ],
            );
        });
    };
    let description = describe(configure).await;
    let [listings, plain, tree] = description.panels("main") else {
        panic!("three panels");
    };

    assert_eq!(
        listings.sortable_columns(&description),
        ["minutes", "level", "owner", "title"]
    );
    let filters: Vec<&str> = listings
        .filter_fields(&description)
        .iter()
        .map(|field| field.handle.as_str())
        .collect();
    assert_eq!(filters, ["level", "owner"]);

    assert_eq!(plain.sortable_columns(&description), ["title"]);
    assert!(plain.filter_fields(&description).is_empty());
    assert!(tree.sortable_columns(&description).is_empty());
    assert!(tree.filter_fields(&description).is_empty());
}

/// The place of a routable leaf.
fn place<'a>(id: LeafId, content_type: &'a str, ancestors: &'a [LeafId]) -> LeafPlace<'a> {
    LeafPlace {
        id,
        content_type,
        ancestors,
        under_data: false,
    }
}

#[laravel::test]
async fn panels_resolve_their_paths_and_include_leaves() {
    let description = describe(kitchen_with_sections(vec![
        (
            "Content",
            vec![
                Panel::tree("Kitchens")
                    .from("/")
                    .exclude(["/archive", "/gone"]),
                Panel::list("Archive")
                    .from("/archive")
                    .content_type::<Kitchen>(),
            ],
        ),
        ("Data", vec![people(), Panel::single("Home").leaf("/")]),
    ]))
    .await;
    let (home, archive, old, below, person) = (leaf(1), leaf(2), leaf(3), leaf(4), leaf(5));
    let paths = Paths(vec![("/", home), ("/archive", archive)]);

    // The tree's root and its excluded branches; `/gone` resolves to nothing and is skipped.
    let resolved = description
        .resolve_panel("main", "kitchens", &paths)
        .expect("the panel exists");
    assert_eq!(resolved.root, Some(PanelRoot::Leaf(home)));
    assert_eq!(
        resolved.excluded,
        [ExcludedBranch {
            leaf: archive,
            children_panel: Some("archive".to_owned()),
        }]
    );
    let single = description
        .resolve_panel("main", "home", &paths)
        .expect("the panel exists");
    assert_eq!(single.root, Some(PanelRoot::Leaf(home)));
    assert!(single.excluded.is_empty());
    assert_eq!(description.resolve_panel("main", "nope", &paths), None);
    assert_eq!(description.resolve_panel("other", "kitchens", &paths), None);

    let under_home = [home];
    let under_archive = [archive, home];
    let under_old = [old, archive, home];
    let home_place = place(home, "kitchen", &[]);
    let archive_place = place(archive, "kitchen", &under_home);
    let old_place = place(old, "kitchen", &under_archive);
    let below_old = place(below, "kitchen", &under_old);
    let person_in_archive = place(person, "person", &under_archive);
    let person_place = LeafPlace {
        id: person,
        content_type: "person",
        ancestors: &[],
        under_data: true,
    };

    assert_eq!(
        handles(&description.panels_including("main", &home_place, &paths)),
        ["kitchens", "home"]
    );
    // An excluded leaf is in the tree; its descendants are not.
    assert_eq!(
        handles(&description.panels_including("main", &archive_place, &paths)),
        ["kitchens"]
    );
    assert_eq!(
        handles(&description.panels_including("main", &old_place, &paths)),
        ["archive"]
    );
    assert!(
        description
            .panels_including("main", &below_old, &paths)
            .is_empty()
    );
    assert_eq!(
        handles(&description.panels_including("main", &person_place, &paths)),
        ["people"]
    );
    // A list includes only the leaves of its content type.
    let archive_list = description
        .resolve_panel("main", "archive", &paths)
        .expect("the panel exists");
    assert!(description.panel_includes("main", "archive", &archive_list, &old_place));
    assert!(!description.panel_includes("main", "archive", &archive_list, &person_in_archive));

    // Paths that resolve to nothing: only the list under `/_data` still has a root.
    let nothing = Paths(Vec::new());
    let unresolved = description
        .resolve_panel("main", "kitchens", &nothing)
        .expect("the panel exists");
    assert_eq!(unresolved.root, None);
    assert!(unresolved.excluded.is_empty());
    assert!(!description.panel_includes("main", "kitchens", &unresolved, &home_place));
    assert!(
        description
            .panels_including("main", &home_place, &nothing)
            .is_empty()
    );
    assert_eq!(
        handles(&description.panels_including("main", &person_place, &nothing)),
        ["people"]
    );
    // A panel the group does not have includes nothing.
    assert!(!description.panel_includes("main", "nope", &resolved, &home_place));
}

#[laravel::test]
async fn an_excluded_branch_names_the_tree_panel_that_starts_there() {
    let description = describe(kitchen_with(vec![
        Panel::tree("Pages").from("/").exclude(["/docs", "/drafts"]),
        Panel::tree("Documentation").from("/docs"),
    ]))
    .await;
    let (home, docs, drafts) = (leaf(1), leaf(2), leaf(3));
    let paths = Paths(vec![("/", home), ("/docs", docs), ("/drafts", drafts)]);

    let pages = description
        .resolve_panel("main", "pages", &paths)
        .expect("the panel exists");

    assert_eq!(
        pages.excluded,
        [
            ExcludedBranch {
                leaf: docs,
                children_panel: Some("documentation".to_owned()),
            },
            ExcludedBranch {
                leaf: drafts,
                children_panel: None,
            },
        ]
    );
}

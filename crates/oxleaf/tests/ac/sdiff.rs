//! SDIFF: the schema snapshot, the schema diff and the commands `oxleaf:schema:diff` and
//! `oxleaf:schema:snapshot`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs; the others check what the
//! ACs stand on and carry no AC ID. `diff(base, V)` is the diff of the snapshot of `DiffBase` (its
//! description, its site groups, no migrations) against the description and site groups of the
//! variant `V`, with no registered migrations unless a test names some. Every test runs on both
//! databases; the commands run in the test's process against files below the app's own directory
//! under `target/`, and the check of the `starter` binary runs it through `TestApp::bin`, which the
//! gate `build` builds.

use std::path::Path;
use std::sync::Arc;

use ChangeClass::{Breaking, Safe};
use oxleaf::Oxleaf;
use oxleaf::migrate::{
    Change, ChangeClass, ContentMigration, MigrationInfo, Migrations, SchemaDiff, SiteGroupInfo,
    Snapshot, diff,
};
use oxleaf::schema::{List, SchemaDescription};
use oxleaf::site::SiteRegistry;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::diff_base::{self, C1, C2};

/// The key prefix of the fields of `post`.
const P: &str = "content-type.post.field.";

/// What an app's code declares: its description, its site groups and its registered migrations.
struct Code {
    app: TestApp,
    schema: Arc<SchemaDescription>,
    site_groups: Vec<SiteGroupInfo>,
    registered: Vec<MigrationInfo>,
}

impl Code {
    fn snapshot(&self) -> Snapshot {
        Snapshot::current(&self.schema, &self.site_groups, &self.registered)
    }
}

async fn code(configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> Code {
    let app = TestApp::builder().configure(configure).build().await;
    let schema = app.resolve::<SchemaDescription>();
    let site_groups = SiteGroupInfo::list(&app.resolve::<SiteRegistry>());
    let registered = app.resolve::<Migrations>().registered();
    Code {
        app,
        schema,
        site_groups,
        registered,
    }
}

/// The snapshot of `DiffBase`: its description, its site groups, no migrations.
async fn base() -> Snapshot {
    code(diff_base::configure).await.snapshot()
}

/// `diff(base, V)`.
async fn diff_base_with(variant: fn(&mut Oxleaf)) -> SchemaDiff {
    let base = base().await;
    let variant = code(variant).await;
    diff(&base, &variant.schema, &variant.site_groups, &[])
}

fn keys(found: &SchemaDiff) -> Vec<(String, ChangeClass)> {
    found
        .changes
        .iter()
        .map(|change| (change.key.clone(), change.class))
        .collect()
}

fn key(text: &str, class: ChangeClass) -> (String, ChangeClass) {
    (text.to_owned(), class)
}

fn field(rest: &str, class: ChangeClass) -> (String, ChangeClass) {
    key(&format!("{P}{rest}"), class)
}

fn change(key: &str, class: ChangeClass, reindex: bool, covered_by: Option<&str>) -> Change {
    Change {
        key: key.to_owned(),
        class,
        reindex,
        covered_by: covered_by.map(str::to_owned),
        recorded_migration: None,
    }
}

/// A breaking change without a migration whose key a migration the snapshot lists covers.
fn recorded(key: &str, id: &str) -> Change {
    Change {
        recorded_migration: Some(id.to_owned()),
        ..change(key, Breaking, false, None)
    }
}

/// `snapshot` with exactly the migrations `ids` recorded in it.
fn recording(snapshot: &Snapshot, ids: &[&str]) -> Snapshot {
    Snapshot {
        migrations: ids.iter().map(|id| (*id).to_owned()).collect(),
        ..snapshot.clone()
    }
}

/// `f` of the command checks: a file below the app's own directory holding the JSON of the
/// snapshot of `DiffBase`.
async fn snapshot_file(app: &TestApp) -> String {
    write_snapshot(app, "f.json", &base().await)
}

/// `f2` of the recorded-migration checks: a file beside `f` holding the JSON of the snapshot of
/// `DiffBase` with `C1`'s ID as its only migration.
async fn recording_file(app: &TestApp) -> String {
    write_snapshot(app, "f2.json", &recording(&base().await, &[C1::ID]))
}

fn write_snapshot(app: &TestApp, name: &str, snapshot: &Snapshot) -> String {
    let file = app.asset_root().join("snapshot").join(name);
    std::fs::create_dir_all(file.parent().expect("a directory")).expect("created");
    std::fs::write(&file, snapshot.to_json()).expect("written");
    file.to_string_lossy().into_owned()
}

/// The baseline hint for the snapshot at `path`: three lines, each ending in a line break.
fn baseline_hint(path: &str) -> String {
    format!(
        "Only migration IDs absent from the snapshot at {path} can cover new changes.\n\
         If the migration was released or applied to any database, add a new migration with a new \
         ID. Restoring a snapshot does not rerun an applied migration.\n\
         Otherwise, restore the original snapshot, extend the migration, then write a new snapshot.\n"
    )
}

/// An app of the variant "`summary` removed" with `C1` registered.
async fn summary_removed_with_c1() -> Code {
    code(|ox| {
        diff_base::summary_removed::configure(ox);
        ox.migration::<C1>();
    })
    .await
}

#[laravel::test]
async fn ac_sdiff_01_the_snapshot_json_has_its_members_in_order_and_reads_back() {
    let code = code(|ox| {
        diff_base::configure(ox);
        ox.migration::<C1>();
    })
    .await;

    let json = code.snapshot().to_json();

    let value: Value = serde_json::from_str(&json).expect("JSON");
    let object = value.as_object().expect("an object");
    let members: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        members,
        ["oxleaf_snapshot", "migrations", "site_groups", "schema"]
    );
    assert_eq!(object["oxleaf_snapshot"], json!(1));
    assert_eq!(object["migrations"], json!([C1::ID]));
    assert_eq!(
        object["site_groups"],
        json!([{ "handle": "main", "sites": ["main-en", "main-nl"] }])
    );
    assert_eq!(object["schema"], code.schema.to_value());
    assert!(json.ends_with("}\n"), "{json}");
    assert!(!json.ends_with("\n\n"), "{json}");
    assert!(json.starts_with("{\n  \"oxleaf_snapshot\": 1,\n"), "{json}");
    let read = Snapshot::from_json(&json).expect("a snapshot");
    assert_eq!(read.to_json(), json);
}

#[laravel::test]
async fn ac_sdiff_02_the_same_schema_has_no_changes() {
    let found = diff_base_with(diff_base::configure).await;

    assert_eq!(found.changes, []);
}

#[laravel::test]
async fn ac_sdiff_03_a_removed_field_is_breaking() {
    let found = diff_base_with(diff_base::summary_removed::configure).await;

    assert_eq!(
        found.changes,
        [change(
            &format!("{P}summary.removed"),
            Breaking,
            false,
            None
        )]
    );
}

#[laravel::test]
async fn ac_sdiff_04_an_added_field_is_safe() {
    let found = diff_base_with(diff_base::subtitle_added::configure).await;

    assert_eq!(
        found.changes,
        [change(&format!("{P}subtitle.added"), Safe, false, None)]
    );
}

#[laravel::test]
async fn ac_sdiff_05_a_renamed_field_is_an_addition_and_a_removal() {
    let found = diff_base_with(diff_base::summary_renamed::configure).await;

    assert_eq!(
        keys(&found),
        [
            field("intro.added", Safe),
            field("summary.removed", Breaking)
        ]
    );
}

#[laravel::test]
async fn ac_sdiff_06_another_field_type_is_only_type_changed() {
    let found = diff_base_with(diff_base::rating_string::configure).await;

    assert_eq!(keys(&found), [field("rating.type-changed", Breaking)]);
}

#[laravel::test]
async fn ac_sdiff_07_a_lower_text_maximum_narrows_and_a_higher_one_widens() {
    let lower = diff_base_with(diff_base::title_max_60::configure).await;
    let higher = diff_base_with(diff_base::title_max_200::configure).await;

    assert_eq!(keys(&lower), [field("title.narrowed.max", Breaking)]);
    assert_eq!(keys(&higher), [field("title.widened", Safe)]);
}

#[laravel::test]
async fn ac_sdiff_08_a_removed_option_narrows_and_an_added_one_widens() {
    let removed = diff_base_with(diff_base::format_without_video::configure).await;
    let added = diff_base_with(diff_base::format_with_audio::configure).await;

    assert_eq!(
        keys(&removed),
        [field("format.narrowed.option.video", Breaking)]
    );
    assert_eq!(keys(&added), [field("format.widened", Safe)]);
}

#[laravel::test]
async fn ac_sdiff_09_required_and_a_minimum_count_change_the_publish_rule() {
    let found = diff_base_with(diff_base::summary_required_blocks_min::configure).await;

    assert_eq!(
        keys(&found),
        [
            field("blocks.publish-rule-changed", Safe),
            field("summary.publish-rule-changed", Safe)
        ]
    );
}

#[laravel::test]
async fn ac_sdiff_10_shared_is_breaking_and_indexed_needs_a_reindex() {
    let shared = diff_base_with(diff_base::rating_shared::configure).await;
    let indexed = diff_base_with(diff_base::rating_indexed::configure).await;

    assert_eq!(
        shared.changes,
        [change(
            &format!("{P}rating.shared-added"),
            Breaking,
            false,
            None
        )]
    );
    assert_eq!(
        indexed.changes,
        [change(
            &format!("{P}rating.indexed-added"),
            Safe,
            true,
            None
        )]
    );
}

#[laravel::test]
async fn ac_sdiff_11_a_block_gone_from_its_set_narrows_the_field_and_removes_the_block() {
    let found = diff_base_with(diff_base::post_block_without_quote::configure).await;

    assert_eq!(
        keys(&found),
        [
            key("block.quote.removed", Breaking),
            field("blocks.narrowed.block.quote", Breaking)
        ]
    );
}

#[laravel::test]
async fn ac_sdiff_12_a_denied_mark_narrows_and_an_allowed_node_widens() {
    let denied = diff_base_with(diff_base::body_deny_bold::configure).await;
    let allowed = diff_base_with(diff_base::body_allow_image::configure).await;

    assert_eq!(keys(&denied), [field("body.narrowed.mark.bold", Breaking)]);
    assert_eq!(keys(&allowed), [field("body.widened", Safe)]);
}

#[laravel::test]
async fn ac_sdiff_13_content_types_removed_added_and_made_non_routable() {
    let removed = diff_base_with(diff_base::person_removed::configure).await;
    let added = diff_base_with(diff_base::event_added::configure).await;
    let non_routable = diff_base_with(diff_base::post_non_routable::configure).await;

    assert_eq!(
        keys(&removed),
        [
            key("content-type.person.removed", Breaking),
            field("author.removed", Breaking)
        ]
    );
    assert_eq!(keys(&added), [key("content-type.event.added", Safe)]);
    assert!(
        keys(&non_routable).contains(&key("content-type.post.routable-changed", Breaking)),
        "{non_routable:?}"
    );
}

#[laravel::test]
async fn ac_sdiff_14_single_to_multiple_and_nullable_to_required_change_the_shape() {
    let multiple = diff_base_with(diff_base::author_multiple::configure).await;
    let not_nullable = diff_base_with(diff_base::rating_required_number::configure).await;

    assert_eq!(keys(&multiple), [field("author.shape-changed", Breaking)]);
    assert!(
        keys(&not_nullable).contains(&field("rating.shape-changed", Breaking)),
        "{not_nullable:?}"
    );
}

#[laravel::test]
async fn ac_sdiff_15_a_label_and_a_panel_are_safe_meta_and_panel_changes() {
    let found = diff_base_with(diff_base::headline_and_panel::configure).await;

    assert_eq!(
        keys(&found),
        [
            field("title.meta-changed", Safe),
            key("panels.main.changed", Safe)
        ]
    );
}

#[laravel::test]
async fn ac_sdiff_16_only_a_migration_newer_than_the_snapshot_covers_a_change() {
    let base = base().await;
    let variant = code(|ox| {
        diff_base::summary_removed::configure(ox);
        ox.migration::<C1>();
    })
    .await;
    let recorded = Snapshot {
        migrations: vec![C1::ID.to_owned()],
        ..base.clone()
    };

    let newer = diff(
        &base,
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );
    let older = diff(
        &recorded,
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );

    assert_eq!(
        newer.changes,
        [change(
            &format!("{P}summary.removed"),
            Breaking,
            false,
            Some(C1::ID)
        )]
    );
    assert!(newer.uncovered().is_empty());
    assert_eq!(
        older.changes,
        [Change {
            recorded_migration: Some(C1::ID.to_owned()),
            ..change(&format!("{P}summary.removed"), Breaking, false, None)
        }]
    );
    assert_eq!(older.uncovered(), [&older.changes[0]]);
}

#[laravel::test]
async fn ac_sdiff_17_a_trailing_star_covers_breaking_changes_only() {
    let base = base().await;
    let variant = code(|ox| {
        diff_base::summary_renamed::configure(ox);
        ox.migration::<C2>();
    })
    .await;

    let found = diff(
        &base,
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );

    assert_eq!(
        found.changes,
        [
            change(&format!("{P}intro.added"), Safe, false, None),
            change(
                &format!("{P}summary.removed"),
                Breaking,
                false,
                Some(C2::ID)
            ),
        ]
    );
}

#[laravel::test]
async fn the_lowest_matching_migration_id_covers_a_change() {
    let base = base().await;
    let variant = code(diff_base::summary_removed::configure).await;
    let registered = [
        MigrationInfo {
            id: C2::ID.to_owned(),
            covers: vec!["content-type.post.*".to_owned()],
        },
        MigrationInfo {
            id: C1::ID.to_owned(),
            covers: vec![format!("{P}summary.removed")],
        },
        MigrationInfo {
            id: "2026_01_01_000000_unrelated".to_owned(),
            covers: vec!["content-type.page.*".to_owned()],
        },
    ];

    let found = diff(&base, &variant.schema, &variant.site_groups, &registered);

    assert_eq!(found.changes[0].covered_by.as_deref(), Some(C1::ID));
}

#[laravel::test]
async fn a_snapshot_that_is_not_one_is_invalid_json() {
    let valid = base().await.to_json();
    let mut other_version: Value = serde_json::from_str(&valid).expect("JSON");
    other_version["oxleaf_snapshot"] = json!(2);
    let mut extra: Value = serde_json::from_str(&valid).expect("JSON");
    extra["comment"] = json!("x");
    let mut no_groups: Value = serde_json::from_str(&valid).expect("JSON");
    no_groups
        .as_object_mut()
        .expect("an object")
        .remove("site_groups");

    for text in [
        "{}".to_owned(),
        "[]".to_owned(),
        "not json".to_owned(),
        other_version.to_string(),
        extra.to_string(),
        no_groups.to_string(),
    ] {
        assert!(
            matches!(
                Snapshot::from_json(&text),
                Err(oxleaf::schema::SchemaError::InvalidJson(_))
            ),
            "{text}"
        );
    }
}

#[laravel::test]
async fn ac_sdiff_18_the_diff_command_lists_an_uncovered_change_and_exits_10() {
    let variant = code(diff_base::summary_removed::configure).await;
    let f = snapshot_file(&variant.app).await;

    let output = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f])
        .await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    assert_eq!(
        output.stdout,
        "breaking  content-type.post.field.summary.removed (no migration)\n\
         Changes: 1 (breaking: 1, without a migration: 1, safe: 0)\n",
        "{output:?}"
    );
}

#[laravel::test]
async fn ac_sdiff_19_the_diff_command_prints_one_json_object() {
    let variant = code(diff_base::summary_removed::configure).await;
    let f = snapshot_file(&variant.app).await;

    let output = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f, "--json"])
        .await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    let printed: Value = serde_json::from_str(&output.stdout).expect("one JSON object");
    assert_eq!(
        printed,
        json!({
            "path": f,
            "changes": [{
                "key": "content-type.post.field.summary.removed",
                "class": "breaking",
                "reindex": false,
                "covered_by": null,
            }],
            "breaking": 1,
            "uncovered": 1,
        })
    );
}

#[laravel::test]
async fn ac_sdiff_20_a_covered_change_exits_0_and_names_the_migration() {
    let variant = code(|ox| {
        diff_base::summary_removed::configure(ox);
        ox.migration::<C1>();
    })
    .await;
    let f = snapshot_file(&variant.app).await;

    let output = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f])
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(
        output.stdout.contains(&format!(
            "breaking  content-type.post.field.summary.removed (covered by {})",
            C1::ID
        )),
        "{output:?}"
    );
}

#[laravel::test]
async fn ac_sdiff_21_a_safe_change_exits_0_and_11_with_strict() {
    let variant = code(diff_base::subtitle_added::configure).await;
    let f = snapshot_file(&variant.app).await;

    let plain = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f])
        .await;
    let strict = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f, "--strict"])
        .await;

    assert_eq!(plain.exit_code, 0, "{plain:?}");
    assert_eq!(strict.exit_code, 11, "{strict:?}");
    for output in [&plain, &strict] {
        assert!(
            output
                .stdout
                .lines()
                .any(|line| line == "safe      content-type.post.field.subtitle.added"),
            "{output:?}"
        );
    }
}

fn entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .expect("listed")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[laravel::test]
async fn ac_sdiff_22_a_missing_or_unreadable_snapshot_exits_12_and_creates_nothing() {
    let code = code(diff_base::configure).await;
    let directory = code.app.asset_root().join("snapshots");
    std::fs::create_dir_all(&directory).expect("created");
    let missing = directory.join("none").join("oxleaf-schema.json");
    let missing_path = missing.to_string_lossy().into_owned();
    let empty = directory.join("empty.json");
    std::fs::write(&empty, "{}").expect("written");
    let empty_path = empty.to_string_lossy().into_owned();

    let absent = code
        .app
        .command(&["oxleaf:schema:diff", "--path", &missing_path])
        .await;
    let unreadable = code
        .app
        .command(&["oxleaf:schema:diff", "--path", &empty_path])
        .await;

    assert_eq!(absent.exit_code, 12, "{absent:?}");
    assert_eq!(
        absent.stderr,
        format!("No schema snapshot at {missing_path}. Run oxleaf:schema:snapshot.\n"),
        "{absent:?}"
    );
    assert_eq!(absent.stdout, "", "{absent:?}");
    assert_eq!(unreadable.exit_code, 12, "{unreadable:?}");
    assert_eq!(unreadable.stdout, "", "{unreadable:?}");
    assert!(!missing.exists());
    assert_eq!(entries(&directory), ["empty.json"]);
    assert_eq!(std::fs::read_to_string(&empty).expect("read"), "{}");
}

#[laravel::test]
async fn ac_sdiff_23_the_snapshot_refuses_an_uncovered_change_unless_accepted() {
    let variant = code(diff_base::summary_removed::configure).await;
    let f = snapshot_file(&variant.app).await;
    let before = std::fs::read(&f).expect("read");

    let refused = variant
        .app
        .command(&["oxleaf:schema:snapshot", "--path", &f])
        .await;
    let unchanged = std::fs::read(&f).expect("read");
    let accepted = variant
        .app
        .command(&["oxleaf:schema:snapshot", "--path", &f, "--accept-breaking"])
        .await;

    assert_eq!(refused.exit_code, 10, "{refused:?}");
    assert!(
        refused
            .stdout
            .contains("breaking  content-type.post.field.summary.removed (no migration)"),
        "{refused:?}"
    );
    for hint in ["No file was written", "--accept-breaking", "migration"] {
        assert!(refused.stderr.contains(hint), "{refused:?}");
    }
    assert_eq!(unchanged, before);
    assert_eq!(accepted.exit_code, 0, "{accepted:?}");
    assert_eq!(
        accepted.stdout,
        format!("Wrote {f} (1 changes since the last snapshot).\n"),
        "{accepted:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&f).expect("read"),
        variant.snapshot().to_json()
    );
    let directory = Path::new(&f).parent().expect("a directory");
    assert_eq!(entries(directory), ["f.json"]);
}

#[laravel::test]
async fn the_snapshot_command_writes_a_first_snapshot_and_creates_its_directory() {
    let code = code(diff_base::configure).await;
    let file = code
        .app
        .asset_root()
        .join("new")
        .join("deeper")
        .join("s.json");
    let path = file.to_string_lossy().into_owned();

    let first = code
        .app
        .command(&["oxleaf:schema:snapshot", "--path", &path])
        .await;
    let again = code
        .app
        .command(&["oxleaf:schema:snapshot", "--path", &path])
        .await;

    assert_eq!(first.exit_code, 0, "{first:?}");
    assert_eq!(first.stdout, format!("Wrote {path} (first snapshot).\n"));
    assert_eq!(again.exit_code, 0, "{again:?}");
    assert_eq!(
        again.stdout,
        format!("Wrote {path} (0 changes since the last snapshot).\n")
    );
    assert_eq!(
        std::fs::read_to_string(&file).expect("read"),
        code.snapshot().to_json()
    );
}

#[laravel::test]
async fn the_snapshot_command_leaves_an_unreadable_file_untouched() {
    let code = code(diff_base::configure).await;
    let file = code.app.asset_root().join("broken.json");
    std::fs::write(&file, "not a snapshot").expect("written");
    let path = file.to_string_lossy().into_owned();

    let output = code
        .app
        .command(&[
            "oxleaf:schema:snapshot",
            "--path",
            &path,
            "--accept-breaking",
        ])
        .await;

    assert_eq!(output.exit_code, 12, "{output:?}");
    assert_eq!(output.stdout, "", "{output:?}");
    assert!(output.stderr.contains(&path), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(&file).expect("read"),
        "not a snapshot"
    );
}

#[laravel::test]
async fn ac_sdiff_24_the_starter_writes_its_first_snapshot_and_then_has_no_changes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let work = app.asset_root().join("work");
    std::fs::create_dir_all(&work).expect("created");
    assert_eq!(entries(&work), Vec::<String>::new());

    let snapshot = app
        .bin("starter")
        .current_dir(&work)
        .args(&["oxleaf:schema:snapshot"])
        .run()
        .await;
    let file = work.join("database").join("oxleaf-schema.json");
    let written = std::fs::read_to_string(&file);
    let strict = app
        .bin("starter")
        .current_dir(&work)
        .args(&["oxleaf:schema:diff", "--strict"])
        .run()
        .await;

    assert_eq!(snapshot.exit_code, 0, "{snapshot:?}");
    assert_eq!(
        snapshot.stdout, "Wrote database/oxleaf-schema.json (first snapshot).\n",
        "{snapshot:?}"
    );
    let written: Value = serde_json::from_str(&written.expect("the file exists")).expect("JSON");
    assert_eq!(
        written["schema"],
        app.resolve::<SchemaDescription>().to_value()
    );
    assert_eq!(strict.exit_code, 0, "{strict:?}");
    assert_eq!(strict.stdout, "No changes.\n", "{strict:?}");
}

#[laravel::test]
async fn ac_sdiff_26_a_removed_site_is_breaking_and_an_added_site_safe() {
    let removed = diff_base_with(diff_base::main_nl_removed::configure).await;
    let added = diff_base_with(diff_base::main_de_added::configure).await;

    assert_eq!(keys(&removed), [key("site.main-nl.removed", Breaking)]);
    assert_eq!(keys(&added), [key("site.main-de.added", Safe)]);
}

#[laravel::test]
async fn ac_sdiff_27_a_field_that_stops_following_is_a_safe_change() {
    let found = diff_base_with(diff_base::rating_not_following::configure).await;

    assert_eq!(
        found.changes,
        [change(
            &format!("{P}rating.follows-changed"),
            Safe,
            false,
            None
        )]
    );
}

#[laravel::test]
async fn ac_sdiff_28_a_migration_the_snapshot_lists_is_named_but_covers_nothing() {
    let base = base().await;
    let variant = summary_removed_with_c1().await;
    let removed = format!("{P}summary.removed");
    assert!(base.migrations.is_empty());

    let listed = diff(
        &recording(&base, &[C1::ID]),
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );
    let newer = diff(
        &base,
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );
    let unregistered = diff(
        &recording(&base, &[C1::ID]),
        &variant.schema,
        &variant.site_groups,
        &[],
    );

    assert_eq!(listed.changes, [recorded(&removed, C1::ID)]);
    assert_eq!(listed.uncovered(), [&listed.changes[0]]);
    assert_eq!(
        newer.changes,
        [change(&removed, Breaking, false, Some(C1::ID))]
    );
    assert_eq!(
        unregistered.changes,
        [change(&removed, Breaking, false, None)]
    );
}

#[laravel::test]
async fn ac_sdiff_29_a_listed_star_migration_names_only_the_breaking_change() {
    let base = base().await;
    let variant = code(|ox| {
        diff_base::summary_renamed::configure(ox);
        ox.migration::<C2>();
    })
    .await;

    let found = diff(
        &recording(&base, &[C2::ID]),
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );

    assert_eq!(
        found.changes,
        [
            change(&format!("{P}intro.added"), Safe, false, None),
            recorded(&format!("{P}summary.removed"), C2::ID),
        ]
    );
}

#[laravel::test]
async fn ac_sdiff_30_the_lowest_listed_migration_is_named_and_a_newer_one_still_covers() {
    let base = base().await;
    let variant = code(|ox| {
        diff_base::summary_removed::configure(ox);
        ox.migration::<C1>();
        ox.migration::<C2>();
    })
    .await;
    let removed = format!("{P}summary.removed");

    let both = diff(
        &recording(&base, &[C1::ID, C2::ID]),
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );
    let only_c1 = diff(
        &recording(&base, &[C1::ID]),
        &variant.schema,
        &variant.site_groups,
        &variant.registered,
    );

    assert_eq!(both.changes, [recorded(&removed, C1::ID)]);
    assert_eq!(
        only_c1.changes,
        [change(&removed, Breaking, false, Some(C2::ID))]
    );
    assert!(only_c1.uncovered().is_empty());
}

#[laravel::test]
async fn ac_sdiff_31_the_diff_command_names_the_recorded_migration_and_hints_the_baseline() {
    let variant = summary_removed_with_c1().await;
    let f2 = recording_file(&variant.app).await;
    let f = snapshot_file(&variant.app).await;

    let listed = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f2])
        .await;
    let newer = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f])
        .await;

    assert_eq!(listed.exit_code, 10, "{listed:?}");
    assert_eq!(
        listed.stdout,
        "breaking  content-type.post.field.summary.removed (no migration; \
         2026_02_01_000000_drop_summary is already in the snapshot)\n\
         Changes: 1 (breaking: 1, without a migration: 1, safe: 0)\n",
        "{listed:?}"
    );
    assert_eq!(listed.stderr, baseline_hint(&f2), "{listed:?}");
    assert_eq!(newer.exit_code, 0, "{newer:?}");
    assert_eq!(newer.stderr, "", "{newer:?}");
}

#[laravel::test]
async fn restoring_the_snapshot_does_not_make_an_applied_migration_run_again() {
    let variant = summary_removed_with_c1().await;
    let path = recording_file(&variant.app).await;
    let app = &variant.app;
    let first = app.command(&["oxleaf:content:migrate"]).await;
    assert_eq!(first.exit_code, 0, "{first:?}");
    assert!(first.stdout.contains(C1::ID), "{first:?}");

    let listed = app.command(&["oxleaf:schema:diff", "--path", &path]).await;
    assert_eq!(listed.exit_code, 10, "{listed:?}");
    assert!(
        listed.stderr.contains("applied to any database"),
        "{listed:?}"
    );

    std::fs::write(&path, base().await.to_json()).expect("restored");
    let restored = app.command(&["oxleaf:schema:diff", "--path", &path]).await;
    assert_eq!(restored.exit_code, 0, "{restored:?}");
    let second = app.command(&["oxleaf:content:migrate"]).await;
    assert_eq!(second.exit_code, 0, "{second:?}");
    assert_eq!(second.stdout, "Nothing to migrate.\n");
}

#[laravel::test]
async fn ac_sdiff_32_the_json_of_the_diff_command_names_the_recorded_migration() {
    let variant = summary_removed_with_c1().await;
    let f2 = recording_file(&variant.app).await;

    let output = variant
        .app
        .command(&["oxleaf:schema:diff", "--path", &f2, "--json"])
        .await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    let printed: Value = serde_json::from_str(&output.stdout).expect("one JSON object");
    assert_eq!(
        printed,
        json!({
            "path": f2,
            "changes": [{
                "key": "content-type.post.field.summary.removed",
                "class": "breaking",
                "reindex": false,
                "covered_by": null,
                "recorded_migration": "2026_02_01_000000_drop_summary",
            }],
            "breaking": 1,
            "uncovered": 1,
        })
    );
    assert_eq!(output.stderr, baseline_hint(&f2), "{output:?}");
}

#[laravel::test]
async fn ac_sdiff_33_the_snapshot_command_refuses_and_hints_the_baseline() {
    let variant = summary_removed_with_c1().await;
    let f2 = recording_file(&variant.app).await;
    let before = std::fs::read(&f2).expect("read");

    let refused = variant
        .app
        .command(&["oxleaf:schema:snapshot", "--path", &f2])
        .await;

    assert_eq!(refused.exit_code, 10, "{refused:?}");
    assert!(
        refused
            .stdout
            .contains("(no migration; 2026_02_01_000000_drop_summary is already in the snapshot)"),
        "{refused:?}"
    );
    assert!(
        refused.stderr.contains("No file was written"),
        "{refused:?}"
    );
    assert!(refused.stderr.ends_with(&baseline_hint(&f2)), "{refused:?}");
    assert_eq!(std::fs::read(&f2).expect("read"), before);
}

#[laravel::test]
async fn ac_sdiff_34_turning_a_table_on_or_off_is_a_safe_meta_change() {
    #[derive(oxleaf::FieldGroup)]
    struct Spec {
        pub label: String,
    }
    #[derive(oxleaf::ContentType)]
    #[content_type(non_routable, handle = "product")]
    #[label(en = "Product")]
    struct Cards {
        pub title: String,
        pub specs: List<Spec>,
    }
    #[derive(oxleaf::ContentType)]
    #[content_type(non_routable, handle = "product")]
    #[label(en = "Product")]
    struct Table {
        pub title: String,
        #[field(table)]
        pub specs: List<Spec>,
    }
    let cards = code(|ox| {
        ox.content_type::<Cards>();
        crate::schemas::main_group(ox);
    })
    .await;
    let table = code(|ox| {
        ox.content_type::<Table>();
        crate::schemas::main_group(ox);
    })
    .await;

    for (old, new) in [(&cards, &table), (&table, &cards)] {
        let found = diff(&old.snapshot(), &new.schema, &new.site_groups, &[]);
        assert_eq!(
            keys(&found),
            [key("content-type.product.field.specs.meta-changed", Safe)]
        );
    }
}

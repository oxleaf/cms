//! The schema diff: every change between a snapshot and the running code, each with a change key,
//! a class and, for a breaking change, the content migration that covers it.

use std::collections::BTreeSet;
use std::fmt::Display;

use serde::Serialize;

use super::{MigrationInfo, SiteGroupInfo, Snapshot};
use crate::schema::{AssetKind, FieldDef, FieldKind, OptionDef, SchemaDescription};

/// Whether a change can make stored content unreadable, left out on read or save-blocking
/// (`breaking`), or not (`safe`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeClass {
    /// The change can make stored content unreadable, left out on read or save-blocking; wire form
    /// `breaking`.
    Breaking,
    /// The change leaves stored content as readable and saveable as before; wire form `safe`.
    Safe,
}

impl ChangeClass {
    /// `breaking` or `safe`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            ChangeClass::Breaking => "breaking",
            ChangeClass::Safe => "safe",
        }
    }
}

/// One change between a snapshot and the running code.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Change {
    /// The change key, such as `content-type.article.field.summary.removed`.
    pub key: String,
    /// Whether the change is breaking or safe.
    pub class: ChangeClass,
    /// Whether the change takes effect in lists and search only after `oxleaf:index:rebuild`.
    pub reindex: bool,
    /// For a breaking change: the lowest ID of the registered migrations that are newer than the
    /// snapshot and name the key in their `COVERS`.
    pub covered_by: Option<String>,
    /// For a breaking change without `covered_by`: the lowest ID of the registered migrations that
    /// the snapshot already lists and that name the key in their `COVERS`. Such a migration covers
    /// nothing new, because the snapshot is the baseline, so the change stays without a migration
    /// and this field only names the migration. Left out of the JSON when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded_migration: Option<String>,
}

/// The changes between a snapshot and the running code, ascending by key.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize)]
pub struct SchemaDiff {
    /// Every change, ascending by key.
    pub changes: Vec<Change>,
}

impl SchemaDiff {
    /// The breaking changes without a covering migration, ascending by key.
    #[must_use]
    pub fn uncovered(&self) -> Vec<&Change> {
        self.changes
            .iter()
            .filter(|change| change.class == ChangeClass::Breaking && change.covered_by.is_none())
            .collect()
    }
}

/// Compares a snapshot with the running code's description, site groups and registered content
/// migrations.
///
/// Content types, blocks, field groups and their fields are compared by handle, so a rename shows
/// as a removal plus an addition. A breaking change is covered by a registered migration that the
/// snapshot does not list when one of its `COVERS` entries equals the change key, or ends in `*`
/// and the key starts with the text before the `*`. A breaking change that nothing covers gets
/// `recorded_migration` when a registered migration that the snapshot does list matches it the
/// same way.
#[must_use]
pub fn diff(
    snapshot: &Snapshot,
    current: &SchemaDescription,
    site_groups: &[SiteGroupInfo],
    registered: &[MigrationInfo],
) -> SchemaDiff {
    let mut changes = Changes::default();
    let old = &snapshot.schema;

    content_types(&mut changes, old, current);
    blocks(&mut changes, old, current);
    groups(&mut changes, old, current);
    sites(&mut changes, &snapshot.site_groups, site_groups);
    panels(&mut changes, old, current);
    if old.rich_text().mark_order != current.rich_text().mark_order {
        changes.safe("rich-text.mark-order-changed".to_owned());
    }

    let mut changes = changes.0;
    changes.sort_by(|a, b| a.key.cmp(&b.key));
    let (recorded, newer): (Vec<&MigrationInfo>, Vec<&MigrationInfo>) = registered
        .iter()
        .partition(|migration| snapshot.migrations.contains(&migration.id));
    for change in &mut changes {
        if change.class == ChangeClass::Breaking {
            change.covered_by = lowest_covering(&newer, &change.key);
            if change.covered_by.is_none() {
                change.recorded_migration = lowest_covering(&recorded, &change.key);
            }
        }
    }
    SchemaDiff { changes }
}

/// The lowest ID of the migrations that name `key` in their `COVERS`.
fn lowest_covering(migrations: &[&MigrationInfo], key: &str) -> Option<String> {
    migrations
        .iter()
        .filter(|migration| migration.covers.iter().any(|entry| covers(entry, key)))
        .map(|migration| &migration.id)
        .min()
        .cloned()
}

/// Whether a `COVERS` entry matches a change key.
fn covers(entry: &str, key: &str) -> bool {
    match entry.strip_suffix('*') {
        Some(prefix) => key.starts_with(prefix),
        None => entry == key,
    }
}

#[derive(Default)]
struct Changes(Vec<Change>);

impl Changes {
    fn push(&mut self, key: String, class: ChangeClass, reindex: bool) {
        self.0.push(Change {
            key,
            class,
            reindex,
            covered_by: None,
            recorded_migration: None,
        });
    }

    fn breaking(&mut self, key: String) {
        self.push(key, ChangeClass::Breaking, false);
    }

    fn safe(&mut self, key: String) {
        self.push(key, ChangeClass::Safe, false);
    }

    fn reindex(&mut self, key: String) {
        self.push(key, ChangeClass::Safe, true);
    }
}

fn content_types(changes: &mut Changes, old: &SchemaDescription, new: &SchemaDescription) {
    for def in new.content_types() {
        if old.content_type(&def.handle).is_none() {
            changes.safe(format!("content-type.{}.added", def.handle));
        }
    }
    for before in old.content_types() {
        let owner = format!("content-type.{}", before.handle);
        let Some(after) = new.content_type(&before.handle) else {
            changes.breaking(format!("{owner}.removed"));
            continue;
        };
        if before.routable != after.routable {
            changes.breaking(format!("{owner}.routable-changed"));
        }
        if before.title != after.title {
            changes.reindex(format!("{owner}.title-changed"));
        }
        let reordered = fields(changes, &owner, &before.fields, &after.fields);
        if reordered
            || before.label != after.label
            || before.label_plural != after.label_plural
            || before.icon != after.icon
            || before.children != after.children
            || before.page != after.page
            || before.preview != after.preview
            || before.tabs != after.tabs
        {
            changes.safe(format!("{owner}.meta-changed"));
        }
    }
}

fn blocks(changes: &mut Changes, old: &SchemaDescription, new: &SchemaDescription) {
    for def in new.blocks() {
        if old.block(&def.handle).is_none() {
            changes.safe(format!("block.{}.added", def.handle));
        }
    }
    for before in old.blocks() {
        let owner = format!("block.{}", before.handle);
        let Some(after) = new.block(&before.handle) else {
            changes.breaking(format!("{owner}.removed"));
            continue;
        };
        let reordered = fields(changes, &owner, &before.fields, &after.fields);
        if reordered
            || before.label != after.label
            || before.label_plural != after.label_plural
            || before.help != after.help
            || before.icon != after.icon
        {
            changes.safe(format!("{owner}.meta-changed"));
        }
    }
}

fn groups(changes: &mut Changes, old: &SchemaDescription, new: &SchemaDescription) {
    for def in new.groups() {
        if old.group(&def.handle).is_none() {
            changes.safe(format!("group.{}.added", def.handle));
        }
    }
    for before in old.groups() {
        let owner = format!("group.{}", before.handle);
        let Some(after) = new.group(&before.handle) else {
            // The fields that used the group report their own changes.
            changes.safe(format!("{owner}.removed"));
            continue;
        };
        let reordered = fields(changes, &owner, &before.fields, &after.fields);
        if reordered || before.label != after.label {
            changes.safe(format!("{owner}.meta-changed"));
        }
    }
}

/// Compares the fields of one owner by handle; returns whether the fields both sides have are in
/// another order.
fn fields(changes: &mut Changes, owner: &str, old: &[FieldDef], new: &[FieldDef]) -> bool {
    for after in new {
        if !old.iter().any(|before| before.handle == after.handle) {
            changes.safe(format!("{owner}.field.{}.added", after.handle));
        }
    }
    for before in old {
        match new.iter().find(|after| after.handle == before.handle) {
            Some(after) => field(
                changes,
                &format!("{owner}.field.{}", before.handle),
                before,
                after,
            ),
            None => changes.breaking(format!("{owner}.field.{}.removed", before.handle)),
        }
    }
    let handles = |fields: &[FieldDef]| -> Vec<String> {
        fields.iter().map(|field| field.handle.clone()).collect()
    };
    reordered(&handles(old), &handles(new))
}

/// What comparing the options of two fields of the same type found.
#[derive(Default)]
struct KindChanges {
    /// Another stored shape.
    shape: bool,
    /// The suffixes after `narrowed.`, such as `max` or `option.video`.
    narrowed: Vec<String>,
    widened: bool,
    /// A minimum count changed.
    publish_rule: bool,
    /// Option labels, picker groups or the order of a list changed.
    meta: bool,
}

impl KindChanges {
    /// A maximum: `narrowed.max` when one was added or lowered, widened when one was removed or
    /// raised.
    fn max<T: PartialOrd + Copy>(&mut self, old: Option<T>, new: Option<T>) {
        match (old, new) {
            (None, Some(_)) => self.narrowed.push("max".to_owned()),
            (Some(old), Some(new)) if new < old => self.narrowed.push("max".to_owned()),
            (Some(_), None) => self.widened = true,
            (Some(old), Some(new)) if new > old => self.widened = true,
            _ => {}
        }
    }

    /// A number minimum: `narrowed.min` when one was added or raised, widened when one was removed
    /// or lowered.
    fn min(&mut self, old: Option<f64>, new: Option<f64>) {
        match (old, new) {
            (None, Some(_)) => self.narrowed.push("min".to_owned()),
            (Some(old), Some(new)) if new > old => self.narrowed.push("min".to_owned()),
            (Some(_), None) => self.widened = true,
            (Some(old), Some(new)) if new < old => self.widened = true,
            _ => {}
        }
    }

    /// A minimum count, a publish-tier rule.
    fn min_count(&mut self, old: Option<u32>, new: Option<u32>) {
        if old != new {
            self.publish_rule = true;
        }
    }

    /// An allowed set: `narrowed.<name>.<item>` per item that is gone, widened when an item is new,
    /// meta when the items both sides have are in another order.
    fn set<T: PartialEq + Display>(&mut self, name: &str, old: &[T], new: &[T]) {
        for item in old {
            if !new.contains(item) {
                self.narrowed.push(format!("{name}.{item}"));
            }
        }
        if new.iter().any(|item| !old.contains(item)) {
            self.widened = true;
        }
        if reordered(old, new) {
            self.meta = true;
        }
    }

    fn options(&mut self, old: &[OptionDef], new: &[OptionDef]) {
        let values = |options: &[OptionDef]| -> Vec<String> {
            options.iter().map(|option| option.value.clone()).collect()
        };
        self.set("option", &values(old), &values(new));
        if old.iter().any(|before| {
            new.iter()
                .any(|after| after.value == before.value && after.label != before.label)
        }) {
            self.meta = true;
        }
    }

    /// `not nullable → nullable` only allows more; the reverse changes the stored shape.
    fn nullable(&mut self, old: bool, new: bool) {
        if old && !new {
            self.shape = true;
        } else if !old && new {
            self.widened = true;
        }
    }
}

fn wires<T: Copy>(items: &[T], wire: impl Fn(T) -> &'static str) -> Vec<&'static str> {
    items.iter().map(|item| wire(*item)).collect()
}

fn kind_changes(old: &FieldKind, new: &FieldKind) -> KindChanges {
    let mut found = KindChanges::default();
    match (old, new) {
        (
            FieldKind::Text {
                multiline: old_multiline,
                max: old_max,
                monospace: old_monospace,
            },
            FieldKind::Text {
                multiline,
                max,
                monospace,
            },
        ) => {
            found.meta = old_monospace != monospace;
            found.max(*old_max, *max);
            if *old_multiline && !*multiline {
                found.narrowed.push("single-line".to_owned());
            } else if !*old_multiline && *multiline {
                found.widened = true;
            }
        }
        (FieldKind::RichText(old), FieldKind::RichText(new)) => {
            found.set("node", &old.nodes, &new.nodes);
            found.set("mark", &old.marks, &new.marks);
            found.set("heading-level", &old.heading_levels, &new.heading_levels);
            found.set(
                "link-type",
                &wires(&old.link_types, |t| t.wire()),
                &wires(&new.link_types, |t| t.wire()),
            );
        }
        (
            FieldKind::Number {
                integer: old_integer,
                min: old_min,
                max: old_max,
                nullable: old_nullable,
            },
            FieldKind::Number {
                integer,
                min,
                max,
                nullable,
            },
        ) => {
            // An integer is a valid decimal, but not the reverse.
            if !*old_integer && *integer {
                found.shape = true;
            } else if *old_integer && !*integer {
                found.widened = true;
            }
            found.nullable(*old_nullable, *nullable);
            found.max(*old_max, *max);
            found.min(*old_min, *min);
        }
        (FieldKind::DateTime { precision: old }, FieldKind::DateTime { precision: new }) => {
            if old != new {
                found.shape = true;
            }
        }
        (
            FieldKind::Select {
                options: old_options,
                nullable: old_nullable,
            },
            FieldKind::Select { options, nullable },
        ) => {
            found.options(old_options, options);
            found.nullable(*old_nullable, *nullable);
        }
        (
            FieldKind::MultiSelect {
                options: old_options,
                min: old_min,
                max: old_max,
            },
            FieldKind::MultiSelect { options, min, max },
        ) => {
            found.options(old_options, options);
            found.max(*old_max, *max);
            found.min_count(*old_min, *min);
        }
        (
            FieldKind::Relation {
                to: old_to,
                multiple: old_multiple,
                min: old_min,
                max: old_max,
                full: old_full,
            },
            FieldKind::Relation {
                to,
                multiple,
                min,
                max,
                full,
            },
        ) => {
            found.meta = old_full != full;
            if old_multiple != multiple {
                found.shape = true;
            }
            found.set("to", old_to, to);
            found.max(*old_max, *max);
            found.min_count(*old_min, *min);
        }
        (
            FieldKind::Asset {
                accept: old_accept,
                multiple: old_multiple,
                min: old_min,
                max: old_max,
            },
            FieldKind::Asset {
                accept,
                multiple,
                min,
                max,
            },
        ) => {
            if old_multiple != multiple {
                found.shape = true;
            }
            // An empty list accepts every asset type.
            let accepted = |accept: &[AssetKind]| {
                if accept.is_empty() {
                    wires(&AssetKind::ALL, AssetKind::wire)
                } else {
                    wires(accept, AssetKind::wire)
                }
            };
            found.set("accept", &accepted(old_accept), &accepted(accept));
            found.max(*old_max, *max);
            found.min_count(*old_min, *min);
        }
        (FieldKind::Link { link_types: old }, FieldKind::Link { link_types: new }) => {
            found.set(
                "link-type",
                &wires(old, |t| t.wire()),
                &wires(new, |t| t.wire()),
            );
        }
        (
            FieldKind::Blocks {
                blocks: old_blocks,
                groups: old_groups,
                min: old_min,
                max: old_max,
            },
            FieldKind::Blocks {
                blocks,
                groups,
                min,
                max,
            },
        ) => {
            found.set("block", old_blocks, blocks);
            if old_groups != groups {
                found.meta = true;
            }
            found.max(*old_max, *max);
            found.min_count(*old_min, *min);
        }
        (FieldKind::Struct { group: old }, FieldKind::Struct { group: new }) => {
            if old != new {
                found.shape = true;
            }
        }
        (
            FieldKind::List {
                group: old_group,
                min: old_min,
                max: old_max,
                table: old_table,
            },
            FieldKind::List {
                group,
                min,
                max,
                table,
            },
        ) => {
            found.meta = old_table != table;
            if old_group != group {
                found.shape = true;
            }
            found.max(*old_max, *max);
            found.min_count(*old_min, *min);
        }
        // Boolean and email have no options; two different types never reach here.
        _ => {}
    }
    found
}

/// Compares two fields with the same owner and handle; `prefix` is `<owner>.field.<handle>`.
fn field(changes: &mut Changes, prefix: &str, old: &FieldDef, new: &FieldDef) {
    if old.kind.field_type() != new.kind.field_type() {
        changes.breaking(format!("{prefix}.type-changed"));
        return;
    }
    let found = kind_changes(&old.kind, &new.kind);
    if found.shape {
        changes.breaking(format!("{prefix}.shape-changed"));
    }
    let narrowed: BTreeSet<&String> = found.narrowed.iter().collect();
    for suffix in narrowed {
        changes.breaking(format!("{prefix}.narrowed.{suffix}"));
    }
    if found.widened {
        changes.safe(format!("{prefix}.widened"));
    }
    match (old.shared, new.shared) {
        (false, true) => changes.breaking(format!("{prefix}.shared-added")),
        (true, false) => changes.safe(format!("{prefix}.shared-removed")),
        _ => {}
    }
    if old.follows != new.follows {
        changes.safe(format!("{prefix}.follows-changed"));
    }
    match (old.indexed, new.indexed) {
        (false, true) => changes.reindex(format!("{prefix}.indexed-added")),
        (true, false) => changes.safe(format!("{prefix}.indexed-removed")),
        _ => {}
    }
    if found.publish_rule || old.required != new.required {
        changes.safe(format!("{prefix}.publish-rule-changed"));
    }
    // A default in another stored shape follows from the shape change.
    if !found.shape && old.default != new.default {
        changes.safe(format!("{prefix}.default-changed"));
    }
    if found.meta
        || old.label != new.label
        || old.help != new.help
        || old.tab != new.tab
        || old.width != new.width
    {
        changes.safe(format!("{prefix}.meta-changed"));
    }
}

fn sites(changes: &mut Changes, old: &[SiteGroupInfo], new: &[SiteGroupInfo]) {
    let group_of = |groups: &[SiteGroupInfo], site: &str| -> Option<String> {
        groups
            .iter()
            .find(|group| group.sites.iter().any(|handle| handle == site))
            .map(|group| group.handle.clone())
    };
    for group in new {
        if !old.iter().any(|before| before.handle == group.handle) {
            changes.safe(format!("site-group.{}.added", group.handle));
        }
    }
    for group in old {
        if !new.iter().any(|after| after.handle == group.handle) {
            changes.breaking(format!("site-group.{}.removed", group.handle));
        }
    }
    for group in new {
        for site in &group.sites {
            match group_of(old, site) {
                None => changes.safe(format!("site.{site}.added")),
                Some(before) if before != group.handle => {
                    changes.breaking(format!("site.{site}.group-changed"));
                }
                Some(_) => {}
            }
        }
    }
    for group in old {
        for site in &group.sites {
            if group_of(new, site).is_none() {
                changes.breaking(format!("site.{site}.removed"));
            }
        }
    }
}

/// One change per site group whose panels differ; a site group the description does not list has
/// no panels.
fn panels(changes: &mut Changes, old: &SchemaDescription, new: &SchemaDescription) {
    let mut handles: Vec<&str> = Vec::new();
    for group in old.panels.iter().chain(&new.panels) {
        if !handles.contains(&group.site_group.as_str()) {
            handles.push(&group.site_group);
        }
    }
    for handle in handles {
        if old.panel_sections(handle) != new.panel_sections(handle) {
            changes.safe(format!("panels.{handle}.changed"));
        }
    }
}

/// Whether the items both lists have appear in another order.
fn reordered<T: PartialEq>(old: &[T], new: &[T]) -> bool {
    let kept: Vec<&T> = old.iter().filter(|item| new.contains(item)).collect();
    let now: Vec<&T> = new.iter().filter(|item| old.contains(item)).collect();
    kept != now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_covers_entry_matches_the_key_or_a_prefix_before_a_trailing_star() {
        let key = "content-type.post.field.summary.removed";
        assert!(covers(key, key));
        assert!(covers("content-type.post.*", key));
        assert!(covers("*", key));
        assert!(!covers("content-type.post", key));
        assert!(!covers("content-type.page.*", key));
        assert!(!covers("content-type.post.field.summary.removed.x", key));
        assert!(!covers("content-type.*.removed", key));
    }

    #[test]
    fn a_reorder_counts_only_the_items_both_sides_have() {
        assert!(!reordered(&["a", "b", "c"], &["a", "c"]));
        assert!(!reordered(&["a", "c"], &["a", "b", "c"]));
        assert!(reordered(&["a", "b"], &["b", "a"]));
    }

    #[test]
    fn a_maximum_narrows_when_added_or_lowered_and_widens_when_removed_or_raised() {
        let cases = [
            (None, Some(5), true, false),
            (Some(5), Some(4), true, false),
            (Some(5), None, false, true),
            (Some(5), Some(6), false, true),
            (Some(5), Some(5), false, false),
            (None, None, false, false),
        ];
        for (old, new, narrowed, widened) in cases {
            let mut found = KindChanges::default();
            found.max(old, new);
            assert_eq!(found.narrowed.is_empty(), !narrowed, "{old:?} {new:?}");
            assert_eq!(found.widened, widened, "{old:?} {new:?}");
        }
    }

    #[test]
    fn a_number_minimum_narrows_when_added_or_raised() {
        let mut found = KindChanges::default();
        found.min(Some(1.0), Some(2.0));
        assert_eq!(found.narrowed, ["min"]);
        let mut found = KindChanges::default();
        found.min(Some(1.0), Some(0.5));
        assert!(found.narrowed.is_empty());
        assert!(found.widened);
    }

    #[test]
    fn a_decimal_that_becomes_integer_changes_shape_and_the_reverse_widens() {
        let number = |integer, nullable| FieldKind::Number {
            integer,
            min: None,
            max: None,
            nullable,
        };
        assert!(kind_changes(&number(false, true), &number(true, true)).shape);
        let widened = kind_changes(&number(true, false), &number(false, true));
        assert!(!widened.shape);
        assert!(widened.widened);
        assert!(kind_changes(&number(true, true), &number(true, false)).shape);
    }

    #[test]
    fn an_empty_accept_list_accepts_every_asset_type() {
        let asset = |accept: Vec<AssetKind>| FieldKind::Asset {
            accept,
            multiple: false,
            min: None,
            max: None,
        };
        let narrowed = kind_changes(&asset(Vec::new()), &asset(vec![AssetKind::Image]));
        assert_eq!(
            narrowed.narrowed,
            ["accept.document", "accept.video", "accept.other"]
        );
        let widened = kind_changes(&asset(vec![AssetKind::Image]), &asset(Vec::new()));
        assert!(widened.narrowed.is_empty());
        assert!(widened.widened);
    }

    #[test]
    fn a_site_in_another_group_is_a_breaking_change_and_a_new_group_a_safe_one() {
        let group = |handle: &str, sites: &[&str]| SiteGroupInfo {
            handle: handle.to_owned(),
            sites: sites.iter().map(|site| (*site).to_owned()).collect(),
        };
        let mut changes = Changes::default();
        sites(
            &mut changes,
            &[group("a", &["a-en", "a-nl"]), group("b", &["b-en"])],
            &[group("a", &["a-en"]), group("c", &["b-en", "a-nl"])],
        );
        let keys: Vec<(&str, ChangeClass)> = changes
            .0
            .iter()
            .map(|change| (change.key.as_str(), change.class))
            .collect();
        assert_eq!(
            keys,
            [
                ("site-group.c.added", ChangeClass::Safe),
                ("site-group.b.removed", ChangeClass::Breaking),
                ("site.b-en.group-changed", ChangeClass::Breaking),
                ("site.a-nl.group-changed", ChangeClass::Breaking),
            ]
        );
    }
}

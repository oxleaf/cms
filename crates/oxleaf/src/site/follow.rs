//! Following a site: a site may declare that it follows another site of its group. A save of the
//! followed site's working draft of a leaf then carries into the follower's working draft of that
//! leaf: new blocks arrive, removed blocks go, and a value changes wherever the follower still held
//! the old one. What a follower translated or changed stays.
//!
//! Nothing is stored about following. A value follows for as long as it equals the followed site's
//! value, so declaring, changing or removing `follows` changes no stored content.
//!
//! - [`merge`] is the merge of one save on three documents: the followed site's working draft
//!   before (`base`) and after (`ours`) the save, and the follower's (`theirs`).
//! - [`sync_sites`] runs after every write of a working draft: the shared values of the group and,
//!   for the sites that follow the written site, the merge, as one write per site. A follower that
//!   cannot take the merged document (a maximum its own items already fill) is skipped and
//!   reported; it still gets the shared values.
//! - [`lock`] serializes the draft writes of one leaf in a group with a follower.
//! - [`follow_state`] and [`compare`] say on read which values of a follower differ from the
//!   followed site's and which texts are still the followed site's text.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::shared::{self, NoTargets, WriteContext, changed_shared_paths};
use crate::action::Error;
use crate::editorial::RevisionEvent;
use crate::editorial::revision::{self, Pointers, Record};
use crate::id::{LeafId, RevisionId};
use crate::schema::document::apply::is_empty;
use crate::schema::document::read::{block_type, item_uid};
use crate::schema::{
    ApplyError, FieldDef, FieldKind, FieldPath, Fields, Problem, SchemaDescription,
};
use crate::site::SiteRegistry;
use crate::site::tree::unknown_content_type;
use crate::storage::{
    DocKind, Document, DraftWrite, LocalizationState, RevisionMeta, Stamp, StorageRead, Tx, Variant,
};

/// What [`sync_sites`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncOutcome {
    /// The other sites whose working draft was written, in group order.
    pub synced_sites: Vec<String>,
    /// The followers that could not take the change, in group order.
    pub skipped: Vec<SkippedSite>,
}

/// A follower that could not take a save of the site it follows: its merged document had
/// save-blocking problems, so it kept its own (with the group's shared values).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SkippedSite {
    /// The follower's handle.
    pub site: String,
    /// The save-tier problems of the merged document.
    pub problems: Vec<Problem>,
}

/// The shared-field sync and the follow sync of a write of the working draft of `leaf` on `site`,
/// as one write per site. Called in the transaction of the write, after it; `before` and `after`
/// are that draft's `fields` before and after it.
///
/// For every other site T of the group where the leaf has a localization, enabled or disabled, in
/// group order:
///
/// 1. `D` is T's working draft with the changed shared paths set to the values of `after`.
/// 2. When T follows `site`, `M` is [`merge`] of `before`, `after` and the read form of `D`. The
///    top-level fields where `M` differs from that read form are applied to `D` as the input of a
///    write (`SchemaDescription::apply`, the save tier), so the keys of `D` the schema does not
///    know stay. With a save-blocking problem T is skipped: its document is `D`, and it is listed
///    with the problems.
/// 3. T is written when its document differs from its stored working draft.
///
/// The sites are written with one `write_drafts`, without a version check; each written site's
/// version grows by 1 and it gets a revision `updated` with the detail `{ "synced_from": site }`
/// by the actor and source of `write`. On a site that follows `site`, that revision takes the
/// place of the newest revision when the working draft pointed to it, it is such a sync revision
/// from `site` by the same actor, and neither the live version nor the scheduled snapshot points
/// to it. Otherwise the autosave rule of `editorial::record_revision` decides.
///
/// # Errors
///
/// - `NotFound` for a leaf that has no localization on `site`.
/// - `ValidationFailed` when the shared values do not fit another site's document: a shared value
///   must reach every site.
/// - The storage errors of the reads and writes; when one fails, no other site is written.
pub async fn sync_sites(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    before: &Fields,
    after: &Fields,
    write: &WriteContext<'_>,
) -> Result<SyncOutcome, Error> {
    let schema = Arc::clone(&tx.shared().schema);
    let registry = Arc::clone(&tx.shared().sites);
    let rows = tx.localizations(leaf).await?;
    let Some(own) = rows.iter().find(|row| row.site == site) else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    let content_type = own.content_type.clone();
    let changed = changed_shared_paths(&schema, &content_type, before, after);
    let followers: Vec<String> = registry
        .followers(site)
        .into_iter()
        .map(|follower| follower.handle().to_owned())
        .collect();
    let carries = !followers.is_empty() && !same_values(&schema, &content_type, before, after);
    if changed.is_empty() && !carries {
        return Ok(SyncOutcome::default());
    }
    let after_read = schema
        .read(&content_type, after)
        .map_err(|_| unknown_content_type(&content_type))?;

    let mut documents = Vec::new();
    let mut skipped = Vec::new();
    for row in rows
        .iter()
        .filter(|row| row.site != site && row.state != LocalizationState::Absent)
    {
        let follower = carries && followers.contains(&row.site);
        if changed.is_empty() && !follower {
            continue;
        }
        let Some(stored) = tx.load(leaf, &row.site, Variant::Draft).await? else {
            continue;
        };
        let shared_values = with_shared(
            &schema,
            &content_type,
            &stored.document.fields,
            &after_read,
            &changed,
        )?;
        let mut fields = shared_values.clone();
        if follower {
            // The merge runs on the read form of D (8.3); the top-level fields it changes are
            // applied to D as an `UpdateLeaf` applies its input, so the keys of D that the schema
            // does not know stay, and a field the merge leaves as it is stays untouched.
            let theirs = schema
                .read(&content_type, &shared_values)
                .map_err(|_| unknown_content_type(&content_type))?;
            let merged = merge(&schema, &content_type, before, after, &theirs);
            let input: Fields = merged
                .iter()
                .filter(|(key, value)| theirs.get(*key) != Some(*value))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            if !input.is_empty() {
                match schema.apply(&content_type, Some(&shared_values), &input, &NoTargets) {
                    Ok(applied) => fields = applied.document,
                    Err(ApplyError::Invalid(problems)) => skipped.push(SkippedSite {
                        site: row.site.clone(),
                        problems,
                    }),
                    Err(ApplyError::Schema(_)) => return Err(unknown_content_type(&content_type)),
                }
            }
        }
        if fields != stored.document.fields {
            documents.push((
                row.site.clone(),
                Document {
                    slug: stored.document.slug,
                    fields,
                },
            ));
        }
    }
    if documents.is_empty() {
        return Ok(SyncOutcome {
            synced_sites: Vec::new(),
            skipped,
        });
    }

    let stamp = shared::stamp_of(tx, own, write).await?;
    let mut writes: Vec<(String, DraftWrite)> = documents
        .into_iter()
        .map(|(handle, document)| {
            (
                handle,
                DraftWrite {
                    expected: None,
                    document,
                    stamp: stamp.clone(),
                },
            )
        })
        .collect();
    writes.sort_by(|a, b| a.0.cmp(&b.0));
    let written = tx.write_drafts(leaf, writes).await?;
    let synced_sites: Vec<String> = rows
        .iter()
        .filter(|row| written.iter().any(|(handle, _)| *handle == row.site))
        .map(|row| row.site.clone())
        .collect();
    for handle in &synced_sites {
        let before = rows
            .iter()
            .find(|row| row.site == *handle)
            .map(Pointers::of)
            .unwrap_or_default();
        let joined = if followers.contains(handle) {
            sync_revision(tx, leaf, handle, site, &stamp, before).await?
        } else {
            None
        };
        if let Some(joined) = joined {
            tx.replace_revision(joined.id, DocKind::Draft, stamp.clone())
                .await?;
            tx.set_revision_pointer(leaf, handle, DocKind::Draft, Some(joined.number))
                .await?;
            continue;
        }
        revision::record(
            tx,
            leaf,
            handle,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Updated,
                detail: json!({ "synced_from": site }),
                stamp: &stamp,
                autosave_run: write.autosave_run,
                before,
            },
        )
        .await?;
    }
    Ok(SyncOutcome {
        synced_sites,
        skipped,
    })
}

/// `stored` with the values of `after` (a read form) at the changed shared paths; `stored` as it
/// is when it already holds them, or when no shared path changed.
fn with_shared(
    schema: &SchemaDescription,
    content_type: &str,
    stored: &Fields,
    after: &Fields,
    changed: &[FieldPath],
) -> Result<Fields, Error> {
    if changed.is_empty() {
        return Ok(stored.clone());
    }
    let theirs = schema
        .read(content_type, stored)
        .map_err(|_| unknown_content_type(content_type))?;
    if changed.iter().all(|path| {
        schema.value_at(&theirs, path.as_str()) == schema.value_at(after, path.as_str())
    }) {
        return Ok(stored.clone());
    }
    let input = shared::with_values(schema, &theirs, after, changed);
    match schema.apply(content_type, Some(stored), &input, &NoTargets) {
        Ok(applied) => Ok(applied.document),
        Err(ApplyError::Invalid(problems)) => Err(Error::validation_failed(problems)),
        Err(ApplyError::Schema(_)) => Err(unknown_content_type(content_type)),
    }
}

/// Whether two documents of a content type hold the same values after the tolerant read.
fn same_values(schema: &SchemaDescription, content_type: &str, a: &Fields, b: &Fields) -> bool {
    match (schema.read(content_type, a), schema.read(content_type, b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The newest revision of the follower `handle` that a sync from `site` by the actor of `stamp`
/// takes the place of, or `None`: the working draft pointed to it before the write, neither the
/// live version nor the scheduled snapshot points to it, and it is a revision `updated` with the
/// detail `synced_from` equal to `site`, written by the same actor (kind, user and token).
async fn sync_revision(
    tx: &mut Tx,
    leaf: LeafId,
    handle: &str,
    site: &str,
    stamp: &Stamp,
    before: Pointers,
) -> Result<Option<RevisionMeta>, Error> {
    let newest = before.newest;
    let draft_is_newest = newest > 0 && before.draft == Some(newest);
    let copied = before.live == Some(newest) || before.scheduled == Some(newest);
    if !draft_is_newest || copied {
        return Ok(None);
    }
    let Some(meta) = tx.newest_revision(leaf, handle).await? else {
        return Ok(None);
    };
    let synced_from = meta
        .details
        .as_ref()
        .and_then(|details| details.get("synced_from"))
        .and_then(Value::as_str);
    let joins = meta.number == newest
        && meta.event == RevisionEvent::Updated.as_str()
        && synced_from == Some(site)
        && meta.actor == stamp.actor
        && meta.actor_names.user == stamp.names.user;
    Ok(joins.then_some(meta))
}

/// Takes the row locks of every localization of `leaf` (`Tx::lock_drafts`) when a site of the
/// leaf's group follows another site, so that the draft writes of one leaf in such a group run one
/// after the other; does nothing otherwise. An action calls it before it reads or checks the
/// working draft. Without a follower anywhere in the app it runs no statement.
///
/// # Errors
///
/// `NotFound` for an unknown leaf (in an app with a follower); the storage errors of the lock.
pub async fn lock(tx: &mut Tx, leaf: LeafId) -> Result<(), Error> {
    let registry = Arc::clone(&tx.shared().sites);
    if !registry.sites().any(|site| site.follows().is_some()) {
        return Ok(());
    }
    let group = tx
        .localizations(leaf)
        .await?
        .first()
        .map(|row| row.site_group.clone());
    match group {
        Some(group) if !registry.group_has_follower(&group) => Ok(()),
        Some(_) => lock_leaf(tx, leaf).await,
        None => Err(Error::not_found("leaf", leaf.to_string())),
    }
}

/// [`lock`] for a write on `site`, whose group the registry knows: no statement in a group without
/// a follower, else `Tx::lock_drafts`. A site the registry does not know takes no lock.
///
/// # Errors
///
/// `NotFound` (`leaf`) for an unknown leaf in a group with a follower; the storage errors of the
/// lock.
pub(crate) async fn lock_on(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<(), Error> {
    let registry = Arc::clone(&tx.shared().sites);
    let Some(group) = registry.group_of(site) else {
        return Ok(());
    };
    if !registry.group_has_follower(group.handle()) {
        return Ok(());
    }
    lock_leaf(tx, leaf).await
}

async fn lock_leaf(tx: &mut Tx, leaf: LeafId) -> Result<(), Error> {
    match tx.lock_drafts(leaf).await {
        Ok(()) => Ok(()),
        Err(crate::storage::StorageError::NotFound { .. }) => {
            Err(Error::not_found("leaf", leaf.to_string()))
        }
        Err(error) => Err(error.into()),
    }
}

/// How a follower's working draft of a leaf stands beside the followed site's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FollowState {
    /// The followed site.
    pub site: String,
    /// The paths whose value differs from the followed site's and is no translation, in document
    /// order.
    pub differs: Vec<FieldPath>,
    /// The paths of the texts that are still the followed site's text, in a follower of another
    /// language, in document order.
    pub untranslated: Vec<FieldPath>,
}

/// How the working draft of `leaf` on `site` stands beside the followed site's working draft.
/// `None` when `site` follows no site, or when the leaf has no document on `site` or on the
/// followed site.
///
/// # Errors
///
/// The storage errors of the reads.
pub async fn follow_state(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
) -> Result<Option<FollowState>, Error> {
    let schema = Arc::clone(&tx.shared().schema);
    let registry = Arc::clone(&tx.shared().sites);
    state_of(&*tx, &schema, &registry, leaf, site).await
}

/// [`follow_state`] through any reader: a `Tx`, or the storage handle of a read.
pub(crate) async fn state_of<S: StorageRead + ?Sized>(
    storage: &S,
    schema: &SchemaDescription,
    registry: &SiteRegistry,
    leaf: LeafId,
    site: &str,
) -> Result<Option<FollowState>, Error> {
    let Some(own_site) = registry.site(site) else {
        return Ok(None);
    };
    let Some(followed) = own_site.follows().and_then(|handle| registry.site(handle)) else {
        return Ok(None);
    };
    let Some(own) = storage.load(leaf, site, Variant::Draft).await? else {
        return Ok(None);
    };
    let Some(theirs) = storage
        .load(leaf, followed.handle(), Variant::Draft)
        .await?
    else {
        return Ok(None);
    };
    let (differs, untranslated) = compare(
        schema,
        &own.summary.content_type,
        &theirs.document.fields,
        &own.document.fields,
        other_language(own_site.locale(), followed.locale()),
    );
    Ok(Some(FollowState {
        site: followed.handle().to_owned(),
        differs,
        untranslated,
    }))
}

/// Whether two canonical locales differ in their language subtag (`en` and `nl`; not `en` and
/// `en-GB`).
pub(crate) fn other_language(a: &str, b: &str) -> bool {
    let language = |locale: &str| locale.split('-').next().unwrap_or("").to_owned();
    language(a) != language(b)
}

/// The comparison of a follower's document (`own`) with the followed site's (`followed`), two
/// documents of one content type: (`differs`, `untranslated`), each in document order.
///
/// The walk is that of [`merge`] on two documents: shared paths and fields that do not follow are
/// skipped with everything inside them, field groups are entered, and in a container only the
/// items of `own` that match an item of `followed` are entered. A value field reached is listed by
/// its path in `own`:
///
/// - equal, not empty, a `text` or `rich-text` field, and `other_language`: `untranslated`;
/// - equal otherwise: neither;
/// - different, a `text` or `rich-text` field, and `other_language`: neither (a translation);
/// - different otherwise: `differs`.
///
/// A content type the description does not know gives two empty lists.
#[must_use]
pub fn compare(
    schema: &SchemaDescription,
    content_type: &str,
    followed: &Fields,
    own: &Fields,
    other_language: bool,
) -> (Vec<FieldPath>, Vec<FieldPath>) {
    let (Ok(def), Ok(followed), Ok(own)) = (
        schema.known(content_type),
        schema.read(content_type, followed),
        schema.read(content_type, own),
    ) else {
        return (Vec::new(), Vec::new());
    };
    let mut comparison = Comparison {
        schema,
        shared: shared_paths(schema, content_type),
        other_language,
        differs: Vec::new(),
        untranslated: Vec::new(),
    };
    comparison.fields(&def.fields, &followed, &own, &FieldPath::root(), Some(""));
    (comparison.differs, comparison.untranslated)
}

struct Comparison<'a> {
    schema: &'a SchemaDescription,
    shared: HashSet<String>,
    other_language: bool,
    differs: Vec<FieldPath>,
    untranslated: Vec<FieldPath>,
}

impl Comparison<'_> {
    /// `shared_prefix` is the field path for shared paths (`""` for the document), `None` inside an
    /// item, where no field is shared.
    fn fields(
        &mut self,
        fields: &[FieldDef],
        followed: &Map<String, Value>,
        own: &Map<String, Value>,
        path: &FieldPath,
        shared_prefix: Option<&str>,
    ) {
        for field in fields {
            let shared_path = shared_prefix.map(|prefix| join(prefix, &field.handle));
            if !field.follows
                || shared_path
                    .as_ref()
                    .is_some_and(|key| self.shared.contains(key))
            {
                continue;
            }
            let here = path.child(&field.handle);
            let theirs = self.schema.read_field(field, followed.get(&field.handle));
            let ours = self.schema.read_field(field, own.get(&field.handle));
            match &field.kind {
                FieldKind::Struct { group } => {
                    let empty = Map::new();
                    self.fields(
                        self.schema.group_fields(group),
                        theirs.as_object().unwrap_or(&empty),
                        ours.as_object().unwrap_or(&empty),
                        &here,
                        shared_path.as_deref(),
                    );
                }
                FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                    let theirs = theirs.as_array().map_or(&[][..], Vec::as_slice);
                    for item in ours.as_array().map_or(&[][..], Vec::as_slice) {
                        let Some(item) = item.as_object() else {
                            continue;
                        };
                        let Some(uid) = item_uid(item) else {
                            continue;
                        };
                        let Some(other) = theirs
                            .iter()
                            .filter_map(Value::as_object)
                            .find(|other| same_item(&field.kind, other, item))
                        else {
                            continue;
                        };
                        let item_fields = item_fields(self.schema, &field.kind, item);
                        self.fields(
                            item_fields,
                            other,
                            item,
                            &here.child(&uid.to_string()),
                            None,
                        );
                    }
                }
                kind => {
                    let text = matches!(kind, FieldKind::Text { .. } | FieldKind::RichText(_));
                    if ours == theirs {
                        if self.other_language && text && !is_empty(kind, &ours) {
                            self.untranslated.push(here);
                        }
                    } else if !(self.other_language && text) {
                        self.differs.push(here);
                    }
                }
            }
        }
    }
}

/// The merge of one save of a followed site into a follower's working draft: `base` and `ours`
/// are the followed site's `fields` before and after the save, `theirs` the follower's; all of one
/// content type. Returns the follower's new `fields`.
///
/// For each field of the schema, in declaration order: a shared path is skipped (the shared sync
/// writes it), and so is a field that does not follow, with everything inside it; a field group is
/// merged field by field; a value field takes the value of `ours` when it differs from `base` and
/// the follower still holds the value of `base`. A key the schema does not know stays in
/// `theirs`, and one of `ours` is not copied.
///
/// Containers (blocks fields and lists) are merged in two passes over the whole document. Two items
/// match when they sit in the same container, have the same `_uid` and, for blocks, the same
/// `_type`.
///
/// 1. Every item of `base` without a match in `ours` (removed, moved to another container, or of
///    another type now) is removed from `theirs` with everything in it, and kept aside.
/// 2. Per container: the items of `theirs` that match an item of `base` and of `ours` are merged;
///    when the items all three hold have the same order in `theirs` as in `base` and another in
///    `ours`, they take the order of `ours`, each other item staying after the item it followed;
///    then every item of `ours` without a match in `base` is inserted after the nearest item that
///    precedes it in `ours` and is present (else at the start): an added item as a whole copy,
///    unless one of its `_uid`s already occurs; an item moved here, as the follower's own item
///    kept aside in pass 1 (merged), or as a copy when the follower's item has another type; and
///    nothing when the follower had removed or moved the item itself.
///
/// The merged document never holds one `_uid` twice, and the merge of (`base`, `base`, `theirs`) is
/// `theirs`. A content type the description does not know gives `theirs` unchanged.
#[must_use]
pub fn merge(
    schema: &SchemaDescription,
    content_type: &str,
    base: &Fields,
    ours: &Fields,
    theirs: &Fields,
) -> Fields {
    let (Ok(def), Ok(base), Ok(ours)) = (
        schema.known(content_type),
        schema.read(content_type, base),
        schema.read(content_type, ours),
    ) else {
        return theirs.clone();
    };
    if base == ours {
        return theirs.clone();
    }
    let mut fields = theirs.clone();
    let mut merge = Merge {
        schema,
        shared: shared_paths(schema, content_type),
        removed: HashMap::new(),
        base_items: HashMap::new(),
        base_uids: HashSet::new(),
        uids: HashSet::new(),
    };
    for value in base.values() {
        merge.index_base(value);
    }
    merge.remove_pass(&def.fields, &base, &ours, &mut fields, Some(""));
    for value in fields.values() {
        collect_uids(value, &mut merge.uids);
    }
    merge.follow_fields(&def.fields, &base, &ours, &mut fields, Some(""));
    fields
}

/// The state of one merge.
struct Merge<'a> {
    schema: &'a SchemaDescription,
    /// The shared field paths of the content type.
    shared: HashSet<String>,
    /// The follower's items that pass 1 removed, by `_uid`, as stored.
    removed: HashMap<Uuid, Value>,
    /// Every item of `base`, at any depth, by `_uid` (the first one when a `_uid` repeats).
    base_items: HashMap<Uuid, Map<String, Value>>,
    /// Every `_uid` of `base`, at any depth.
    base_uids: HashSet<Uuid>,
    /// Every `_uid` of the merged document so far.
    uids: HashSet<Uuid>,
}

impl Merge<'_> {
    fn index_base(&mut self, value: &Value) {
        match value {
            Value::Object(object) => {
                if let Some(uid) = item_uid(object) {
                    self.base_uids.insert(uid);
                    self.base_items.entry(uid).or_insert_with(|| object.clone());
                }
                for nested in object.values() {
                    self.index_base(nested);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.index_base(item);
                }
            }
            _ => {}
        }
    }

    /// Whether a field is walked: it follows and is not a shared path. `shared_prefix` is the
    /// path of the level for shared paths, `None` inside an item.
    fn walks(&self, field: &FieldDef, shared_prefix: Option<&str>) -> (bool, Option<String>) {
        let path = shared_prefix.map(|prefix| join(prefix, &field.handle));
        let shared = path.as_ref().is_some_and(|path| self.shared.contains(path));
        (field.follows && !shared, path)
    }

    /// Pass 1: removes from `theirs` every item of `base` without a match in `ours`, in every
    /// container the walk reaches, and keeps it aside.
    fn remove_pass(
        &mut self,
        fields: &[FieldDef],
        base: &Map<String, Value>,
        ours: &Map<String, Value>,
        theirs: &mut Map<String, Value>,
        shared_prefix: Option<&str>,
    ) {
        for field in fields {
            let (walks, path) = self.walks(field, shared_prefix);
            if !walks {
                continue;
            }
            let b = self.schema.read_field(field, base.get(&field.handle));
            let o = self.schema.read_field(field, ours.get(&field.handle));
            match &field.kind {
                FieldKind::Struct { group } => {
                    let Some(Value::Object(t)) = theirs.get_mut(&field.handle) else {
                        continue;
                    };
                    let empty = Map::new();
                    let group_fields = self.schema.group_fields(group);
                    self.remove_pass(
                        group_fields,
                        b.as_object().unwrap_or(&empty),
                        o.as_object().unwrap_or(&empty),
                        t,
                        path.as_deref(),
                    );
                }
                FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                    let Some(Value::Array(t)) = theirs.get_mut(&field.handle) else {
                        continue;
                    };
                    let b = b.as_array().map_or(&[][..], Vec::as_slice);
                    let o = o.as_array().map_or(&[][..], Vec::as_slice);
                    for item in b.iter().filter_map(Value::as_object) {
                        if o.iter()
                            .filter_map(Value::as_object)
                            .any(|other| same_item(&field.kind, item, other))
                        {
                            continue;
                        }
                        if let Some(index) = t.iter().position(|own| {
                            own.as_object()
                                .is_some_and(|own| same_item(&field.kind, item, own))
                        }) {
                            let own = t.remove(index);
                            if let Some(uid) = own.as_object().and_then(item_uid) {
                                self.removed.insert(uid, own);
                            }
                        }
                    }
                    for own in t.iter_mut() {
                        let Some(own) = own.as_object_mut() else {
                            continue;
                        };
                        let (Some(b_item), Some(o_item)) = (
                            find_item(&field.kind, b, own),
                            find_item(&field.kind, o, own),
                        ) else {
                            continue;
                        };
                        let item_fields = item_fields(self.schema, &field.kind, own);
                        self.remove_pass(item_fields, b_item, o_item, own, None);
                    }
                }
                _ => {}
            }
        }
    }

    /// Pass 2 on the fields of one level: the document, a field group or a matched item.
    fn follow_fields(
        &mut self,
        fields: &[FieldDef],
        base: &Map<String, Value>,
        ours: &Map<String, Value>,
        theirs: &mut Map<String, Value>,
        shared_prefix: Option<&str>,
    ) {
        for field in fields {
            let (walks, path) = self.walks(field, shared_prefix);
            if !walks {
                continue;
            }
            let b = self.schema.read_field(field, base.get(&field.handle));
            let o = self.schema.read_field(field, ours.get(&field.handle));
            match &field.kind {
                FieldKind::Struct { group } => {
                    let mut t = match theirs.get(&field.handle) {
                        Some(Value::Object(object)) => object.clone(),
                        stored => match self.schema.read_field(field, stored) {
                            Value::Object(object) => object,
                            _ => Map::new(),
                        },
                    };
                    let previous = t.clone();
                    let empty = Map::new();
                    let group_fields = self.schema.group_fields(group);
                    self.follow_fields(
                        group_fields,
                        b.as_object().unwrap_or(&empty),
                        o.as_object().unwrap_or(&empty),
                        &mut t,
                        path.as_deref(),
                    );
                    if t != previous {
                        theirs.insert(field.handle.clone(), Value::Object(t));
                    }
                }
                FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                    let mut t = match theirs.get(&field.handle) {
                        Some(Value::Array(items)) => items.clone(),
                        _ => Vec::new(),
                    };
                    let previous = t.clone();
                    let b = b.as_array().map_or(&[][..], Vec::as_slice);
                    let o = o.as_array().map_or(&[][..], Vec::as_slice);
                    self.follow_items(&field.kind, b, o, &mut t);
                    if t != previous {
                        theirs.insert(field.handle.clone(), Value::Array(t));
                    }
                }
                _ => {
                    let t = self.schema.read_field(field, theirs.get(&field.handle));
                    if o != b && t == b {
                        theirs.insert(field.handle.clone(), o);
                    }
                }
            }
        }
    }

    /// Pass 2 on one container: matched items, order, added items.
    fn follow_items(
        &mut self,
        container: &FieldKind,
        base: &[Value],
        ours: &[Value],
        theirs: &mut Vec<Value>,
    ) {
        // 1. Matched items.
        for own in theirs.iter_mut() {
            let Some(own) = own.as_object_mut() else {
                continue;
            };
            let (Some(b_item), Some(o_item)) = (
                find_item(container, base, own),
                find_item(container, ours, own),
            ) else {
                continue;
            };
            let item_fields = item_fields(self.schema, container, own);
            self.follow_fields(item_fields, b_item, o_item, own, None);
        }

        // 2. Order.
        let held = |list: &[Value]| -> Vec<Uuid> {
            list.iter()
                .filter_map(Value::as_object)
                .filter(|item| {
                    find_item(container, base, item).is_some()
                        && find_item(container, ours, item).is_some()
                        && theirs_has(container, theirs, item)
                })
                .filter_map(item_uid)
                .collect()
        };
        let in_theirs = held(theirs);
        let in_base = held(base);
        let in_ours = held(ours);
        if in_theirs == in_base && in_ours != in_base {
            reorder(theirs, &in_theirs, &in_ours);
        }

        // 3. Added items.
        for (position, item) in ours.iter().enumerate() {
            let Some(object) = item.as_object() else {
                continue;
            };
            if find_item(container, base, object).is_some() {
                continue;
            }
            let Some(uid) = item_uid(object) else {
                continue;
            };
            let inserted = if self.base_uids.contains(&uid) {
                self.moved_here(container, object, uid)
            } else {
                let mut nested = HashSet::new();
                collect_uids(item, &mut nested);
                self.uids.is_disjoint(&nested).then(|| item.clone())
            };
            let Some(inserted) = inserted else {
                continue;
            };
            let at = ours[..position]
                .iter()
                .rev()
                .filter_map(Value::as_object)
                .find_map(|earlier| {
                    theirs.iter().position(|own| {
                        own.as_object()
                            .is_some_and(|own| same_item(container, earlier, own))
                    })
                })
                .map_or(0, |index| index + 1);
            collect_uids(&inserted, &mut self.uids);
            theirs.insert(at, inserted);
        }
    }

    /// An item of `ours` whose `_uid` occurs in `base` in another container, or here with another
    /// type: the follower's own item when pass 1 removed one of the same type (merged with the items
    /// of `base` and `ours`), a copy of the item of `ours` when it removed one of another type, and
    /// `None` when it removed none.
    fn moved_here(
        &mut self,
        container: &FieldKind,
        item: &Map<String, Value>,
        uid: Uuid,
    ) -> Option<Value> {
        let own = self.removed.remove(&uid)?;
        let same_type = own
            .as_object()
            .is_some_and(|own| block_type(own) == block_type(item));
        if !same_type {
            let mut nested = HashSet::new();
            collect_uids(&Value::Object(item.clone()), &mut nested);
            return self
                .uids
                .is_disjoint(&nested)
                .then(|| Value::Object(item.clone()));
        }
        let Value::Object(mut own) = own else {
            return None;
        };
        let b_item = self.base_items.get(&uid).cloned().unwrap_or_default();
        let item_fields = item_fields(self.schema, container, item);
        self.follow_fields(item_fields, &b_item, item, &mut own, None);
        Some(Value::Object(own))
    }
}

/// Puts the items of `held` (in `theirs` in that order) in the order of `order`; every other item
/// stays directly after the held item it followed, and the items before every held item stay at
/// the start.
fn reorder(theirs: &mut Vec<Value>, held: &[Uuid], order: &[Uuid]) {
    let mut start = Vec::new();
    let mut segments: HashMap<Uuid, Vec<Value>> = HashMap::new();
    let mut current: Option<Uuid> = None;
    for item in theirs.drain(..) {
        let uid = item.as_object().and_then(item_uid);
        match uid {
            Some(uid) if held.contains(&uid) => {
                current = Some(uid);
                segments.entry(uid).or_default().push(item);
            }
            _ => match current {
                Some(uid) => segments.entry(uid).or_default().push(item),
                None => start.push(item),
            },
        }
    }
    theirs.extend(start);
    for uid in order {
        if let Some(segment) = segments.remove(uid) {
            theirs.extend(segment);
        }
    }
}

/// Whether `theirs` holds an item that matches `item`.
fn theirs_has(container: &FieldKind, theirs: &[Value], item: &Map<String, Value>) -> bool {
    theirs.iter().any(|own| {
        own.as_object()
            .is_some_and(|own| same_item(container, item, own))
    })
}

/// The item of `list` that matches `item`.
fn find_item<'a>(
    container: &FieldKind,
    list: &'a [Value],
    item: &Map<String, Value>,
) -> Option<&'a Map<String, Value>> {
    list.iter()
        .filter_map(Value::as_object)
        .find(|other| same_item(container, item, other))
}

/// The fields of an item of a container: a block's by its type, a list item's by the list's field
/// group.
fn item_fields<'a>(
    schema: &'a SchemaDescription,
    container: &FieldKind,
    item: &Map<String, Value>,
) -> &'a [FieldDef] {
    match container {
        FieldKind::List { group, .. } => schema.group_fields(group),
        _ => block_type(item).map_or(&[], |handle| schema.block_fields(handle)),
    }
}

/// Whether two items of one container match: the same `_uid` and, in a blocks field, the same
/// `_type`.
fn same_item(container: &FieldKind, a: &Map<String, Value>, b: &Map<String, Value>) -> bool {
    let (Some(x), Some(y)) = (item_uid(a), item_uid(b)) else {
        return false;
    };
    x == y
        && (matches!(container, FieldKind::List { .. })
            || block_type(a).is_some_and(|kind| block_type(b) == Some(kind)))
}

/// Adds every valid `_uid` in `value`, at any depth, to `uids`.
fn collect_uids(value: &Value, uids: &mut HashSet<Uuid>) {
    match value {
        Value::Object(object) => {
            if let Some(uid) = item_uid(object) {
                uids.insert(uid);
            }
            for nested in object.values() {
                collect_uids(nested, uids);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_uids(item, uids);
            }
        }
        _ => {}
    }
}

/// The shared field paths of a content type.
fn shared_paths(schema: &SchemaDescription, content_type: &str) -> HashSet<String> {
    schema
        .shared_keys(content_type)
        .into_iter()
        .map(|key| key.key)
        .collect()
}

/// `prefix.handle`, or `handle` below the document.
fn join(prefix: &str, handle: &str) -> String {
    if prefix.is_empty() {
        handle.to_owned()
    } else {
        format!("{prefix}.{handle}")
    }
}

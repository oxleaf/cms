//! Translation alignment: merging one site's document of a leaf into another site's document of
//! the same leaf, with blocks and list items aligned by `_uid`.
//!
//! [`merge`] walks the schema description of the leaf's content type over `source` (the fields of
//! the source working draft) and `target` (those of the target working draft):
//!
//! - A shared field path is skipped: the target keeps its value.
//! - A field group is merged field by field.
//! - A container (a blocks field or a list of structs) is merged item by item. Two items match when
//!   they sit in the same container, have the same `_uid` and, for blocks, the same `_type`.
//! - A value field (any other field) takes the source's value: in [`TranslateMode::Replace`] when
//!   the two values differ, in [`TranslateMode::FillEmpty`] when the target's value is empty and the
//!   source's is not. A boolean is never empty; a rich text value is one value.
//! - A key of the target that the schema does not know stays; one of the source is not copied.
//!
//! In a container, `Replace` makes the target's items follow the source's: matched pairs are merged,
//! a source item without a match is copied with everything in it, and a target item without a match
//! is dropped. `FillEmpty` keeps the target's items in their order, merges the matched pairs, and
//! inserts each source item without a match after the nearest item that precedes it in the source
//! and is present in the result (else at the start), unless its `_uid` or a `_uid` nested in it
//! already occurs anywhere in the merged document. A copied item keeps every `_uid`, so the two
//! sites stay aligned for the next run.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::schema::document::apply::is_empty;
use crate::schema::document::read::{block_type, item_uid};
use crate::schema::{FieldDef, FieldKind, Fields, SchemaDescription, SchemaError};

/// How a translation treats what the target already has. Its wire form is snake case.
///
/// - `FillEmpty` (`fill_empty`): only values that are empty in the target take the source's, and
///   source items the target lacks are added; nothing the target has is removed, replaced or
///   reordered.
/// - `Replace` (`replace`): every translatable value takes the source's, and the target's blocks
///   and list items become the source's.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TranslateMode {
    /// `fill_empty`, the default: only the target's empty values take the source's.
    #[default]
    FillEmpty,
    /// `replace`: every translatable value, block and list item takes the source's.
    Replace,
}

impl TranslateMode {
    /// The wire form: `fill_empty` or `replace`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TranslateMode::FillEmpty => "fill_empty",
            TranslateMode::Replace => "replace",
        }
    }
}

/// What a merge did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeCounts {
    /// The value fields that took the source's value, inside matched items included.
    pub fields_copied: u32,
    /// The blocks and list items copied from the source; what is nested in them is not counted.
    pub blocks_added: u32,
    /// The blocks and list items of the target that were dropped; what is nested in them is not
    /// counted.
    pub blocks_removed: u32,
}

/// The result of [`merge`]: the target's merged `fields` and what changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged {
    /// The target's `fields` after the merge.
    pub fields: Fields,
    /// What the merge did: the fields copied and the blocks added and removed.
    pub counts: MergeCounts,
}

impl Merged {
    /// The top-level field handles whose value differs from `target`'s, in the merged document's
    /// key order. Empty when the merge changed nothing.
    #[must_use]
    pub fn changed_keys(&self, target: &Fields) -> Vec<String> {
        self.fields
            .iter()
            .filter(|(key, value)| target.get(*key) != Some(*value))
            .map(|(key, _)| key.clone())
            .collect()
    }
}

/// Merges the stored `fields` of `source` into those of `target`, two documents of one leaf of
/// `content_type` on two sites, in `mode`. Values of the source are taken in their read form.
///
/// # Errors
///
/// `SchemaError::UnknownContentType` for a content type the description does not know.
pub fn merge(
    schema: &SchemaDescription,
    content_type: &str,
    source: &Fields,
    target: &Fields,
    mode: TranslateMode,
) -> Result<Merged, SchemaError> {
    let def = schema.known(content_type)?;
    let source = schema.read(content_type, source)?;
    let mut fields = target.clone();
    let mut walk = Walk {
        schema,
        mode,
        counts: MergeCounts::default(),
        uids: HashSet::new(),
        shared: schema
            .shared_keys(content_type)
            .into_iter()
            .map(|key| key.key)
            .collect(),
    };
    for value in fields.values() {
        collect_uids(value, &mut walk.uids);
    }
    walk.merge_fields(&def.fields, &source, &mut fields, Some(""));
    Ok(Merged {
        fields,
        counts: walk.counts,
    })
}

/// The state of one merge.
struct Walk<'a> {
    schema: &'a SchemaDescription,
    mode: TranslateMode,
    counts: MergeCounts,
    /// Every `_uid` of the merged document so far. Only `FillEmpty` reads it; it only grows,
    /// because `FillEmpty` removes nothing.
    uids: HashSet<Uuid>,
    /// The shared field paths of the content type.
    shared: HashSet<String>,
}

impl Walk<'_> {
    /// Merges the fields of one level: the document, a field group, or a matched item. `prefix`
    /// is the field path of the level for shared paths (`""` for the document), `None` inside an
    /// item, where no field is shared.
    fn merge_fields(
        &mut self,
        fields: &[FieldDef],
        source: &Map<String, Value>,
        target: &mut Map<String, Value>,
        prefix: Option<&str>,
    ) {
        for field in fields {
            let path = prefix.map(|prefix| {
                if prefix.is_empty() {
                    field.handle.clone()
                } else {
                    format!("{prefix}.{}", field.handle)
                }
            });
            if path.as_ref().is_some_and(|path| self.shared.contains(path)) {
                continue;
            }
            let theirs = self.schema.read_field(field, source.get(&field.handle));
            match &field.kind {
                FieldKind::Struct { group } => {
                    let mut ours = match target.get(&field.handle) {
                        Some(Value::Object(object)) => object.clone(),
                        stored => match self.schema.read_field(field, stored) {
                            Value::Object(object) => object,
                            _ => Map::new(),
                        },
                    };
                    let before = ours.clone();
                    let empty = Map::new();
                    let theirs = theirs.as_object().unwrap_or(&empty);
                    let fields = self.schema.group_fields(group);
                    self.merge_fields(fields, theirs, &mut ours, path.as_deref());
                    if ours != before {
                        target.insert(field.handle.clone(), Value::Object(ours));
                    }
                }
                FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                    let mut ours = match target.get(&field.handle) {
                        Some(Value::Array(items)) => items.clone(),
                        _ => Vec::new(),
                    };
                    let before = ours.clone();
                    let theirs = theirs.as_array().map_or(&[][..], Vec::as_slice);
                    self.merge_items(&field.kind, theirs, &mut ours);
                    if ours != before {
                        target.insert(field.handle.clone(), Value::Array(ours));
                    }
                }
                kind => {
                    let ours = self.schema.read_field(field, target.get(&field.handle));
                    let take = match self.mode {
                        TranslateMode::Replace => ours != theirs,
                        TranslateMode::FillEmpty => {
                            is_empty(kind, &ours) && !is_empty(kind, &theirs)
                        }
                    };
                    if take {
                        target.insert(field.handle.clone(), theirs);
                        self.counts.fields_copied += 1;
                    }
                }
            }
        }
    }

    /// Merges the items of one container: `source` in its read form, `target` as stored.
    fn merge_items(&mut self, container: &FieldKind, source: &[Value], target: &mut Vec<Value>) {
        match self.mode {
            TranslateMode::Replace => self.replace_items(container, source, target),
            TranslateMode::FillEmpty => self.fill_items(container, source, target),
        }
    }

    /// `Replace`: the source's order; matched pairs merged, unmatched source items copied,
    /// unmatched target items dropped.
    fn replace_items(&mut self, container: &FieldKind, source: &[Value], target: &mut Vec<Value>) {
        let mut used = vec![false; target.len()];
        let mut result = Vec::with_capacity(source.len());
        for theirs in source {
            let Some(theirs_object) = theirs.as_object() else {
                continue;
            };
            let found = target
                .iter()
                .zip(&used)
                .position(|(ours, used)| !used && same_item(container, theirs_object, ours));
            match found {
                Some(index) => {
                    used[index] = true;
                    let mut ours = target[index].as_object().cloned().unwrap_or_default();
                    let fields = item_fields(self.schema, container, theirs_object);
                    self.merge_fields(fields, theirs_object, &mut ours, None);
                    result.push(Value::Object(ours));
                }
                None => {
                    result.push(theirs.clone());
                    self.counts.blocks_added += 1;
                }
            }
        }
        let dropped = target
            .iter()
            .zip(&used)
            .filter(|(ours, used)| !**used && ours.as_object().and_then(item_uid).is_some())
            .count();
        self.counts.blocks_removed += u32::try_from(dropped).unwrap_or(u32::MAX);
        *target = result;
    }

    /// `FillEmpty`: the target's items stay in their order and the matched pairs are merged; then
    /// each source item without a match is inserted after the nearest preceding source item that is
    /// present, unless one of its `_uid`s already occurs in the merged document.
    fn fill_items(&mut self, container: &FieldKind, source: &[Value], target: &mut Vec<Value>) {
        let mut used = vec![false; target.len()];
        let mut unmatched = Vec::new();
        for (position, theirs) in source.iter().enumerate() {
            let Some(theirs_object) = theirs.as_object() else {
                continue;
            };
            let found = target
                .iter()
                .zip(&used)
                .position(|(ours, used)| !used && same_item(container, theirs_object, ours));
            match found {
                Some(index) => {
                    used[index] = true;
                    let mut ours = target[index].as_object().cloned().unwrap_or_default();
                    let fields = item_fields(self.schema, container, theirs_object);
                    self.merge_fields(fields, theirs_object, &mut ours, None);
                    target[index] = Value::Object(ours);
                }
                None => unmatched.push(position),
            }
        }
        for position in unmatched {
            let theirs = &source[position];
            let mut nested = HashSet::new();
            collect_uids(theirs, &mut nested);
            if !self.uids.is_disjoint(&nested) {
                continue;
            }
            let at = source[..position]
                .iter()
                .rev()
                .filter_map(Value::as_object)
                .find_map(|earlier| {
                    target
                        .iter()
                        .position(|ours| same_item(container, earlier, ours))
                })
                .map_or(0, |index| index + 1);
            target.insert(at, theirs.clone());
            self.uids.extend(nested);
            self.counts.blocks_added += 1;
        }
    }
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

/// Whether a stored target item matches a source item of the same container: the same `_uid` and,
/// in a blocks field, the same `_type`.
fn same_item(container: &FieldKind, source: &Map<String, Value>, target: &Value) -> bool {
    let Some(target) = target.as_object() else {
        return false;
    };
    let (Some(a), Some(b)) = (item_uid(source), item_uid(target)) else {
        return false;
    };
    a == b
        && (matches!(container, FieldKind::List { .. })
            || block_type(source).is_some_and(|kind| block_type(target) == Some(kind)))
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

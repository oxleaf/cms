//! The input rules of the collections of items: blocks and lists of structs, with what a document
//! adds for them: the identifiers of items, the unknown keys a stored item carries over and the
//! nesting limit.
//!
//! A collection is a container: like an embedded struct it reports its own problems before those of
//! its items. Its own save-tier rules come in this order, each at most once per value: an element
//! that is not an object (`validation.type`), a `_uid` that is not a UUID string
//! (`validation.uid`), more items than `max` (`blocks.max`), nesting beyond level 8
//! (`validation.nesting`); then its own publish-tier rules (`blocks.min` or `validation.minItems`,
//! `validation.required`). Then, item by item in array order: the item's identifier used twice
//! (`validation.uid` at the item), a block type the field does not allow (`blocks.notAllowed`, and
//! nothing else of that block is checked), the item's unknown keys (`validation.unknownField`), and
//! its fields by their own rules.
//!
//! A `_uid` is valid when it is a UUID string of 36 characters with hyphens, in any letter case and
//! of any version; it is stored in lowercase and never otherwise changed. An item without `_uid`
//! gets a random version-4 identifier. An item whose `_uid` is not valid has no path of its own, so
//! nothing inside it is checked; the write is refused at the field.

use std::borrow::Cow;
use std::collections::HashMap;

use serde_json::{Map, Value};
use uuid::Uuid;

use super::apply::Check;
use super::read::{self, identifier_value};
use crate::schema::description::{FieldDef, FieldKind};
use crate::schema::messages::{
    BLOCKS_MAX, BLOCKS_MIN, BLOCKS_NOT_ALLOWED, MIN_ITEMS, NESTING, REQUIRED, TYPE, UID,
};
use crate::schema::path::FieldPath;
use crate::schema::problem::{Problem, Tier};
use crate::schema::{Fields, SchemaDescription};

/// The deepest level of blocks and list fields: a field's level is the number of blocks and list
/// fields on the path from the document root to it, itself included.
pub(crate) const MAX_NESTING: usize = 8;

/// The keys of a block that are not field handles.
const BLOCK_KEYS: &[&str] = &["_uid", "_type"];

/// The key of a list item that is not a field handle.
const ITEM_KEYS: &[&str] = &["_uid"];

/// What the items of a collection field are.
#[derive(Clone, Copy)]
pub(crate) enum Items<'d> {
    /// Blocks of the allowed types, in variant order.
    Blocks(&'d [String]),
    /// Items of the field group.
    List(&'d str),
}

impl Items<'_> {
    /// The keys of an item that are not field handles.
    fn reserved(self) -> &'static [&'static str] {
        match self {
            Items::Blocks(_) => BLOCK_KEYS,
            Items::List(_) => ITEM_KEYS,
        }
    }
}

impl Check<'_> {
    /// A blocks field or a list of structs: an array of item objects in editor order, `null`
    /// meaning `[]`. Returns the value to store: the canonical array, or the input itself when an
    /// item does not have the shape of an item (the write is refused then).
    pub(crate) fn collection(
        &mut self,
        field: &FieldDef,
        items: Items<'_>,
        min: Option<u32>,
        max: Option<u32>,
        input: &Value,
        path: &FieldPath,
    ) -> Value {
        let elements = match input {
            Value::Null => &[][..],
            Value::Array(elements) => elements.as_slice(),
            _ => {
                self.invalid(path, TYPE);
                return input.clone();
            }
        };
        let objects: Vec<&Map<String, Value>> =
            elements.iter().filter_map(Value::as_object).collect();
        let level = self.depth + 1;
        let too_deep = level > MAX_NESTING && !elements.is_empty();

        if objects.len() < elements.len() {
            self.invalid(path, TYPE);
        }
        let invalid_uid = objects.iter().any(|object| {
            object
                .get("_uid")
                .is_some_and(|uid| read::identifier(uid).is_none())
        });
        if invalid_uid {
            self.invalid(path, UID);
        }
        if let Some(max) = max
            && objects.len() > max as usize
        {
            self.report(Problem::new(path.clone(), BLOCKS_MAX, Tier::Save).with("max", max));
        }
        if too_deep {
            self.report(Problem::new(path.clone(), NESTING, Tier::Save).with("max", MAX_NESTING));
        }
        self.collection_minimum(field, items, objects.len(), min, path);
        if too_deep {
            // Nothing inside a field beyond level 8 is looked at: the write is refused here.
            return input.clone();
        }

        self.depth = level;
        let mut whole = objects.len() == elements.len();
        let mut stored = Vec::with_capacity(objects.len());
        for object in objects {
            match self.item(items, object, path) {
                Some(item) => stored.push(item),
                None => whole = false,
            }
        }
        self.depth = level - 1;

        if whole {
            Value::Array(stored)
        } else {
            input.clone()
        }
    }

    /// The publish-tier rules of a collection with `count` items: `validation.required` when it
    /// is `required` and empty; else, with fewer items than `min`, `blocks.min` `{ min, block }`
    /// for blocks (`block` the one allowed block type, or `null` when several are allowed) or
    /// `validation.minItems` `{ min }` for a list.
    fn collection_minimum(
        &mut self,
        field: &FieldDef,
        items: Items<'_>,
        count: usize,
        min: Option<u32>,
        path: &FieldPath,
    ) {
        match items {
            Items::List(_) => self.minimum(field, count, min, MIN_ITEMS, path),
            Items::Blocks(allowed) => {
                if field.required && count == 0 {
                    self.report(Problem::new(path.clone(), REQUIRED, Tier::Publish));
                } else if let Some(min) = min
                    && count < min as usize
                {
                    let block = match allowed {
                        [only] => Some(only.as_str()),
                        _ => None,
                    };
                    self.report(
                        Problem::new(path.clone(), BLOCKS_MIN, Tier::Publish)
                            .with("min", min)
                            .with("block", block),
                    );
                }
            }
        }
    }

    /// One item object of a collection at `field_path`: its stored object, or `None` when it
    /// cannot be stored (its `_uid` is not valid, or its block type is not allowed).
    fn item(
        &mut self,
        items: Items<'_>,
        object: &Map<String, Value>,
        field_path: &FieldPath,
    ) -> Option<Value> {
        let uid = match object.get("_uid") {
            None => Uuid::new_v4(),
            // Reported at the field.
            Some(uid) => read::identifier(uid)?,
        };
        let path = field_path.child(&uid.to_string());
        self.identified(uid, &path, true);

        let mut base = Map::new();
        base.insert("_uid".to_owned(), identifier_value(&uid));
        let fields = match items {
            Items::Blocks(allowed) => {
                let Some(block_type) =
                    read::block_type(object).filter(|handle| allowed.iter().any(|a| a == handle))
                else {
                    let received = object.get("_type").and_then(Value::as_str);
                    self.report(
                        Problem::new(path, BLOCKS_NOT_ALLOWED, Tier::Save).with("block", received),
                    );
                    return None;
                };
                base.insert("_type".to_owned(), Value::from(block_type));
                self.description.block_fields(block_type)
            }
            Items::List(group) => self.description.group_fields(group),
        };

        let mut stored = self.merge(fields, base, object, &path, items.reserved());
        // The unknown keys of the stored item with the same identifier under the same top-level
        // field stay. They never replace a key the item now has.
        if let Some(unknown) = self.carry.get(&uid) {
            for (key, value) in unknown {
                if !stored.contains_key(key) {
                    stored.insert(key.clone(), value.clone());
                }
            }
        }
        Some(Value::Object(stored))
    }

    /// An item of the resulting document with the identifier `uid` at `path`, in document order.
    /// `input_set` tells whether it is in a field the input set. When an earlier item has the same
    /// identifier and one of the two is in such a field, the later one is `validation.uid`.
    pub(crate) fn identified(&mut self, uid: Uuid, path: &FieldPath, input_set: bool) {
        let earlier = self.uids.insert(uid, input_set);
        if let Some(earlier_input_set) = earlier {
            self.uids.insert(uid, earlier_input_set || input_set);
            if earlier_input_set || input_set {
                self.invalid(path, UID);
            }
        }
    }

    /// The items of a top-level field that the input does not set: the field keeps its stored
    /// value, and its identifiers take part in the duplicate check.
    pub(crate) fn kept(&mut self, field: &FieldDef, stored: &Value, path: &FieldPath) {
        let description = self.description;
        description.stored_items(&field.kind, stored, path, &mut |uid, path, _, _| {
            self.identified(uid, &path, false);
        });
    }

    /// The unknown keys of the stored items of a top-level field, by identifier, which the items of
    /// the input carry over. The first item with an identifier wins.
    pub(crate) fn carried(
        &self,
        field: &FieldDef,
        stored: &Value,
    ) -> HashMap<Uuid, Map<String, Value>> {
        let mut carried = HashMap::new();
        self.description.stored_items(
            &field.kind,
            stored,
            &FieldPath::root(),
            &mut |uid, _, object, known| {
                carried.entry(uid).or_insert_with(|| {
                    object
                        .iter()
                        .filter(|(key, _)| {
                            !known.reserved.contains(&key.as_str())
                                && !known.fields.iter().any(|field| field.handle == **key)
                        })
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect()
                });
            },
        );
        carried
    }
}

/// What [`SchemaDescription::stored_items`] calls for each item: its identifier, its path, its
/// stored object and the keys it is known to have.
pub(crate) type VisitItem<'v> =
    dyn FnMut(Uuid, FieldPath, &Map<String, Value>, &KnownKeys<'_>) + 'v;

/// The keys an item of a stored document is known to have: its reserved keys and its fields.
pub(crate) struct KnownKeys<'d> {
    pub(crate) reserved: &'static [&'static str],
    pub(crate) fields: &'d [FieldDef],
}

impl SchemaDescription {
    /// Give new items their paths before the save tier looks up references. Keep the original
    /// input when every item already has an identifier, including one that validation will reject.
    pub(super) fn input_with_uids<'i>(
        &self,
        fields: &[FieldDef],
        input: &'i Fields,
        depth: usize,
    ) -> Cow<'i, Fields> {
        let mut prepared = Cow::Borrowed(input);
        for field in fields {
            let Some(value) = input.get(&field.handle) else {
                continue;
            };
            match (&field.kind, value) {
                (FieldKind::Struct { group }, Value::Object(object)) => {
                    if let Cow::Owned(object) =
                        self.input_with_uids(self.group_fields(group), object, depth)
                    {
                        prepared
                            .to_mut()
                            .insert(field.handle.clone(), Value::Object(object));
                    }
                }
                (FieldKind::Blocks { .. } | FieldKind::List { .. }, Value::Array(items))
                    if depth < MAX_NESTING =>
                {
                    for (index, item) in items.iter().enumerate() {
                        let Some(object) = item.as_object() else {
                            continue;
                        };
                        let fields = match &field.kind {
                            FieldKind::List { group, .. } => self.group_fields(group),
                            _ => read::block_type(object).map_or(&[][..], |t| self.block_fields(t)),
                        };
                        let mut item = self.input_with_uids(fields, object, depth + 1);
                        if !object.contains_key("_uid") {
                            item.to_mut()
                                .insert("_uid".to_owned(), identifier_value(&Uuid::new_v4()));
                        }
                        if let Cow::Owned(item) = item {
                            prepared.to_mut()[&field.handle][index] = Value::Object(item);
                        }
                    }
                }
                _ => {}
            }
        }
        prepared
    }

    /// Visits every block and list item with a valid `_uid` in a stored value of a field kind, at
    /// any depth of blocks, lists and embedded structs, in document order: its identifier, its
    /// path (below `path`, the field's path), the stored object and the keys it is known to have.
    /// A block whose type the description does not know has no known fields and nothing below it
    /// is visited. Values of the wrong shape are passed over.
    pub(crate) fn stored_items(
        &self,
        kind: &FieldKind,
        value: &Value,
        path: &FieldPath,
        visit: &mut VisitItem<'_>,
    ) {
        match kind {
            FieldKind::Blocks { .. } | FieldKind::List { .. } => {
                let Some(elements) = value.as_array() else {
                    return;
                };
                for object in elements.iter().filter_map(Value::as_object) {
                    let Some(uid) = read::item_uid(object) else {
                        continue;
                    };
                    let known = match kind {
                        FieldKind::List { group, .. } => KnownKeys {
                            reserved: ITEM_KEYS,
                            fields: self.group_fields(group),
                        },
                        _ => KnownKeys {
                            reserved: BLOCK_KEYS,
                            fields: read::block_type(object)
                                .map_or(&[][..], |handle| self.block_fields(handle)),
                        },
                    };
                    let item_path = path.child(&uid.to_string());
                    visit(uid, item_path.clone(), object, &known);
                    self.stored_fields(known.fields, object, &item_path, visit);
                }
            }
            FieldKind::Struct { group } => {
                if let Some(object) = value.as_object() {
                    self.stored_fields(self.group_fields(group), object, path, visit);
                }
            }
            _ => {}
        }
    }

    /// [`stored_items`](Self::stored_items) for every field of an object that holds `fields`.
    fn stored_fields(
        &self,
        fields: &[FieldDef],
        object: &Map<String, Value>,
        path: &FieldPath,
        visit: &mut VisitItem<'_>,
    ) {
        for field in fields {
            if let Some(value) = object.get(&field.handle) {
                self.stored_items(&field.kind, value, &path.child(&field.handle), visit);
            }
        }
    }
}

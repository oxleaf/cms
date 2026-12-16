//! Shared fields: a field marked `#[shared]` is not translatable, so its value is the same on every
//! site of the group.
//!
//! The working drafts of all localizations of a leaf hold equal values at every shared field path
//! of its content type (a field of the content type, or a field inside its field groups; never a
//! place inside a block or a list item). "Equal" compares the values of the tolerant read.
//!
//! - [`changed_shared_paths`] says which shared values a write changes. With `translate` alone a
//!   write may change none.
//! - `follow::sync_sites` writes the changed values into the working drafts of the other sites, in
//!   the transaction of the write. Each written draft grows its version and gets a revision `updated`
//!   with the detail `synced_from`, which a later save of the same autosave run updates in place
//!   as it does on the site of the write.
//!
//! Live versions and scheduled snapshots are copies: they keep an older shared value until their
//! site publishes again.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

use serde_json::Value;
use uuid::Uuid;

use crate::action::{Error, Principal};
use crate::id::{AssetId, LeafId};
use crate::schema::{AssetFacts, FieldPath, Fields, LeafFacts, RefLookup, SchemaDescription};
use crate::site::tree::unknown_content_type;
use crate::storage::{LeafSummary, Stamp, StampNames, Tx};

/// Who writes the working draft of the site whose values are synced, and as what.
#[derive(Clone, Copy, Debug)]
pub struct WriteContext<'a> {
    /// The actor and source of the write to that site.
    pub principal: &'a Principal,
    /// The autosave run of that write, if it is an autosave.
    pub autosave_run: Option<Uuid>,
}

/// The shared field paths of the content type whose value differs between `before` and `after`,
/// in schema order. The values are compared after the tolerant read. Empty for a content type the
/// schema description does not know.
#[must_use]
pub fn changed_shared_paths(
    schema: &SchemaDescription,
    content_type: &str,
    before: &Fields,
    after: &Fields,
) -> Vec<FieldPath> {
    let (Ok(before), Ok(after)) = (
        schema.read(content_type, before),
        schema.read(content_type, after),
    ) else {
        return Vec::new();
    };
    schema
        .shared_keys(content_type)
        .into_iter()
        .filter(|key| schema.value_at(&before, &key.key) != schema.value_at(&after, &key.key))
        .map(|key| FieldPath::from(key.key))
        .collect()
}

/// `document` with the value of every shared field path of the content type taken from `from`, a
/// stored document of the same leaf on another site (read tolerantly): how a new document joins
/// the shared values of its group.
///
/// # Errors
///
/// `InvalidInput` (`unknown_content_type`) for a content type the schema description does not
/// know.
pub(crate) fn with_shared_values(
    schema: &SchemaDescription,
    content_type: &str,
    mut document: Fields,
    from: &Fields,
) -> Result<Fields, Error> {
    let from = schema
        .read(content_type, from)
        .map_err(|_| unknown_content_type(content_type))?;
    for key in schema.shared_keys(content_type) {
        let mut segments = key.key.split('.');
        let Some(top) = segments.next() else {
            continue;
        };
        let value = schema
            .value_at(&from, &key.key)
            .cloned()
            .unwrap_or(Value::Null);
        let field = document.entry(top.to_owned()).or_insert(Value::Null);
        put(field, segments.collect::<Vec<_>>().as_slice(), value);
    }
    Ok(document)
}

/// The input that sets the values of `after` at `paths` in `theirs` (a read form): each top-level
/// field that holds such a path, as `theirs` has it, with the values of `after` put in.
pub(super) fn with_values(
    schema: &SchemaDescription,
    theirs: &Fields,
    after: &Fields,
    paths: &[FieldPath],
) -> Fields {
    let mut input = Fields::new();
    for path in paths {
        let mut segments = path.segments();
        let Some(top) = segments.next() else {
            continue;
        };
        let value = schema
            .value_at(after, path.as_str())
            .cloned()
            .unwrap_or(Value::Null);
        let field = input
            .entry(top.to_owned())
            .or_insert_with(|| theirs.get(top).cloned().unwrap_or(Value::Null));
        put(field, segments.collect::<Vec<_>>().as_slice(), value);
    }
    input
}

/// Sets `value` at the nested keys `keys` of `target`, making each level an object.
fn put(target: &mut Value, keys: &[&str], value: Value) {
    let Some((first, rest)) = keys.split_first() else {
        *target = value;
        return;
    };
    if !target.is_object() {
        *target = Value::Object(serde_json::Map::new());
    }
    if let Value::Object(object) = target {
        put(
            object.entry((*first).to_owned()).or_insert(Value::Null),
            rest,
            value,
        );
    }
}

/// The stamp of the synced writes: the actor and source of `write`, at the time of the write to the
/// leaf's own site, with the names that write stored. Without such a write by the same actor, the
/// actor's current names and the app clock's now.
pub(super) async fn stamp_of(
    tx: &mut Tx,
    own: &LeafSummary,
    write: &WriteContext<'_>,
) -> Result<Stamp, Error> {
    let by = *write.principal.actor();
    let actor = crate::storage::stamp_actor(by)?;
    let source = write.principal.source().into();
    if own.draft_actor == Some(actor)
        && let Some(at) = own.draft_updated_at
    {
        return Ok(Stamp {
            actor,
            source,
            at,
            names: own.draft_actor_names.clone(),
        });
    }
    let at = tx.shared().clock.now();
    let names = crate::action::actor_ref(tx, by).await?;
    Ok(Stamp {
        actor,
        source,
        at,
        names: StampNames {
            user: names.user,
            name: names.name,
            token_name: names.token_name,
        },
    })
}

/// The reference lookup of a synced value: the value was checked on the leaf's own site, whose
/// group the other sites share, so nothing is looked up again.
pub(super) struct NoTargets;

impl RefLookup for NoTargets {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        None
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

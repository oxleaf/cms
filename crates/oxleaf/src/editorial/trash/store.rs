//! The trash store: the rows of `oxleaf_trash_items`, one per trash item.
//!
//! An action writes the rows with the framework's query builder inside the scope of its `Tx`, so a
//! row commits or rolls back with the trash marks and the asset rows it belongs to. Reads look the
//! rows up on the app's connection. This is the only code that names the table besides its
//! migration.

use std::collections::{BTreeMap, HashMap};

use laravel::db::{FromRow, col, values};
use laravel::time::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::TrashKind;
use crate::action::{Error, ErrorData, ErrorKind};
use crate::audit::{ActorKind, ActorRef};
use crate::clock::truncate_to_millis;
use crate::id::{LeafId, TokenId, UserId};
use crate::storage::{Exec, StoredJson, Tx, database_error};

/// The trash items' table.
const TABLE: &str = "oxleaf_trash_items";

/// The most ids one statement binds: well below the parameter limits of both databases.
const CHUNK: usize = 1_000;

/// How long an item stays in the trash: 30 days.
pub(crate) const KEPT: SignedDuration = SignedDuration::from_secs(2_592_000);

/// One trash item as stored.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TrashItem {
    /// Insertion order.
    pub(crate) seq: i64,
    /// The trashed leaf or asset.
    pub(crate) id: Uuid,
    pub(crate) kind: TrashKind,
    /// The leaf's site group; `None` for an asset.
    pub(crate) site_group: Option<String>,
    /// The leaf's content type; `None` for an asset.
    pub(crate) content_type: Option<String>,
    /// The leaf's parent leaf when it was trashed; `None` under a root and for an asset.
    pub(crate) parent: Option<LeafId>,
    /// A leaf's title on the first site of its group where it has a document; an asset's
    /// filename.
    pub(crate) label: String,
    /// A leaf's title on every site where it has a document; empty for an asset.
    pub(crate) titles: BTreeMap<String, String>,
    pub(crate) search_text: String,
    /// The other leaves trashed with it; 0 for an asset.
    pub(crate) child_count: u32,
    pub(crate) trashed_at: Timestamp,
    pub(crate) purge_at: Timestamp,
    /// Who moved it to the trash, with the names stored then.
    pub(crate) by: ActorRef,
}

/// A new trash item.
pub(crate) struct NewItem<'a> {
    pub(crate) id: Uuid,
    pub(crate) kind: TrashKind,
    pub(crate) site_group: Option<&'a str>,
    pub(crate) content_type: Option<&'a str>,
    pub(crate) parent: Option<LeafId>,
    pub(crate) label: &'a str,
    pub(crate) titles: &'a BTreeMap<String, String>,
    pub(crate) child_count: u32,
    pub(crate) trashed_at: Timestamp,
    pub(crate) by: &'a ActorRef,
}

/// Writes a trash item inside the scope of `tx`; returns its purge time, 30 days after
/// `trashed_at`.
///
/// # Errors
///
/// The errors of the statement.
pub(crate) async fn insert(tx: &mut Tx, item: &NewItem<'_>) -> Result<Timestamp, Error> {
    let trashed_at = truncate_to_millis(item.trashed_at);
    let purge_at = trashed_at + KEPT;
    let search_text = search_text(item.kind, item.label, item.titles);
    let titles = serde_json::to_value(item.titles).map_err(|error| internal(&error.to_string()))?;
    let by = item.by;
    tx.scope(async |tx| -> Result<(), Error> {
        tx.framework()
            .table(TABLE)?
            .insert(values! {
                id: item.id,
                kind: item.kind.as_str(),
                site_group: item.site_group,
                content_type: item.content_type,
                parent_id: item.parent,
                label: item.label,
                titles: laravel::db::Value::json(&titles),
                search_text: search_text.as_str(),
                child_count: i64::from(item.child_count),
                trashed_at: trashed_at,
                purge_at: purge_at,
                actor_kind: by.kind.as_str(),
                actor_user_id: by.user,
                actor_token_id: by.token,
                actor_name: actor_name(by),
                actor_token_name: by.token_name.as_deref(),
            })
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await?;
    Ok(purge_at)
}

/// The trash item of `id`, read inside the scope of `tx`.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn get(tx: &mut Tx, id: Uuid) -> Result<Option<TrashItem>, Error> {
    tx.scope(async |tx| get_on(&tx.framework(), id).await).await
}

/// The trash item of `id`, read through `exec`.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn get_on(exec: &Exec<'_>, id: Uuid) -> Result<Option<TrashItem>, Error> {
    let row: Option<ItemRow> = exec
        .table(TABLE)?
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)?;
    row.map(stored).transpose()
}

/// Deletes the trash item of `id` inside the scope of `tx`; returns whether there was one.
///
/// # Errors
///
/// The errors of the statement.
pub(crate) async fn remove(tx: &mut Tx, id: Uuid) -> Result<bool, Error> {
    tx.scope(async |tx| -> Result<bool, Error> {
        let deleted = tx
            .framework()
            .table(TABLE)?
            .filter(col("id").eq(id))
            .delete()
            .await
            .map_err(query_error)?;
        Ok(deleted > 0)
    })
    .await
}

/// Deletes the trash items of `ids` inside the scope of `tx`; returns the ones that were there, in
/// the order of `ids`. One read, and one delete when it found items, per chunk of ids.
///
/// # Errors
///
/// The errors of the statements.
pub(crate) async fn remove_many(tx: &mut Tx, ids: &[Uuid]) -> Result<Vec<TrashItem>, Error> {
    let mut found: HashMap<Uuid, TrashItem> = HashMap::new();
    for chunk in ids.chunks(CHUNK) {
        let chunk = chunk.to_vec();
        let items = tx
            .scope(async |tx| -> Result<Vec<TrashItem>, Error> {
                let exec = tx.framework();
                let rows: Vec<ItemRow> = exec
                    .table(TABLE)?
                    .filter(col("id").is_in(chunk.clone()))
                    .get()
                    .await
                    .map_err(query_error)?;
                if !rows.is_empty() {
                    exec.table(TABLE)?
                        .filter(col("id").is_in(chunk))
                        .delete()
                        .await
                        .map_err(query_error)?;
                }
                rows.into_iter().map(stored).collect()
            })
            .await?;
        found.extend(items.into_iter().map(|item| (item.id, item)));
    }
    Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
}

/// Which trash items `trash_list` reads: asset items or not, the leaf items of some site groups,
/// and a text the search text contains.
pub(crate) struct Listing<'a> {
    /// Asset items are included.
    pub(crate) assets: bool,
    /// Leaf items of these site groups are included; none when empty.
    pub(crate) leaf_groups: &'a [String],
    /// Lowercased; matched as a substring of `search_text`, its wildcard characters escaped.
    pub(crate) q: Option<&'a str>,
}

impl Listing<'_> {
    /// The rows of the listing, without order; `None` when it can hold no item.
    fn rows(&self, exec: &Exec<'_>) -> Result<Option<laravel::db::Builder>, Error> {
        let assets = self
            .assets
            .then(|| col("kind").eq(TrashKind::Asset.as_str()));
        let leaves = (!self.leaf_groups.is_empty()).then(|| {
            col("kind").eq(TrashKind::Leaf.as_str())
                & col("site_group").is_in(self.leaf_groups.to_vec())
        });
        let kept = match (assets, leaves) {
            (Some(assets), Some(leaves)) => assets | leaves,
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => return Ok(None),
        };
        Ok(Some(
            exec.table(TABLE)?
                .filter(kept)
                .when_some(self.q, |rows, q| {
                    rows.filter(col("search_text").contains(q))
                }),
        ))
    }

    /// The number of items of the listing.
    ///
    /// # Errors
    ///
    /// The errors of the read.
    pub(crate) async fn count_on(&self, exec: &Exec<'_>) -> Result<u64, Error> {
        match self.rows(exec)? {
            Some(rows) => rows.count().await.map_err(query_error),
            None => Ok(0),
        }
    }

    /// The items of the listing, newest first (`trashed_at` descending, then `seq` descending),
    /// from `offset`, at most `limit`; every one when `limit` is `None`.
    ///
    /// # Errors
    ///
    /// The errors of the read.
    pub(crate) async fn items_on(
        &self,
        exec: &Exec<'_>,
        offset: u64,
        limit: Option<u64>,
    ) -> Result<Vec<TrashItem>, Error> {
        let Some(rows) = self.rows(exec)? else {
            return Ok(Vec::new());
        };
        let rows: Vec<ItemRow> = rows
            .order_by(col("trashed_at").desc())
            .order_by(col("seq").desc())
            .when_some(limit, |rows, limit| rows.offset(offset).limit(limit))
            .get()
            .await
            .map_err(query_error)?;
        rows.into_iter().map(stored).collect()
    }
}

/// Every trash item, newest first: `trashed_at` descending, then `seq` descending.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn all_on(exec: &Exec<'_>) -> Result<Vec<TrashItem>, Error> {
    let rows: Vec<ItemRow> = exec
        .table(TABLE)?
        .order_by(col("trashed_at").desc())
        .order_by(col("seq").desc())
        .get()
        .await
        .map_err(query_error)?;
    rows.into_iter().map(stored).collect()
}

/// The number of trash items, install-wide: what `EmptyTrash` removes, whatever a principal may
/// list.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn count_on(exec: &Exec<'_>) -> Result<u64, Error> {
    exec.table(TABLE)?.count().await.map_err(query_error)
}

/// Every trash item, newest first, read inside the scope of `tx`.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn all(tx: &mut Tx) -> Result<Vec<TrashItem>, Error> {
    tx.scope(async |tx| all_on(&tx.framework()).await).await
}

/// The trash items whose purge time is at or before `now`, by purge time and then `seq`.
///
/// # Errors
///
/// The errors of the read.
pub(crate) async fn due_on(exec: &Exec<'_>, now: Timestamp) -> Result<Vec<TrashItem>, Error> {
    let rows: Vec<ItemRow> = exec
        .table(TABLE)?
        .filter(col("purge_at").le(truncate_to_millis(now)))
        .order_by(col("purge_at").asc())
        .order_by(col("seq").asc())
        .get()
        .await
        .map_err(query_error)?;
    rows.into_iter().map(stored).collect()
}

/// The text `q` of `trash_list` is matched against: the titles, or the filename, joined with
/// spaces and lowercased.
fn search_text(kind: TrashKind, label: &str, titles: &BTreeMap<String, String>) -> String {
    match kind {
        TrashKind::Asset => label.to_lowercase(),
        TrashKind::Leaf => titles
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase(),
    }
}

/// A row of the table as stored.
#[derive(FromRow)]
struct ItemRow {
    seq: i64,
    id: Uuid,
    kind: String,
    site_group: Option<String>,
    content_type: Option<String>,
    parent_id: Option<LeafId>,
    label: String,
    titles: StoredJson,
    search_text: String,
    child_count: i64,
    trashed_at: Timestamp,
    purge_at: Timestamp,
    actor_kind: String,
    actor_user_id: Option<UserId>,
    actor_token_id: Option<TokenId>,
    actor_name: Option<String>,
    actor_token_name: Option<String>,
}

fn stored(row: ItemRow) -> Result<TrashItem, Error> {
    let kind = TrashKind::from_wire(&row.kind).ok_or_else(|| {
        internal(&format!(
            "a stored trash item holds the kind {:?}",
            row.kind
        ))
    })?;
    let actor_kind = ActorKind::from_wire(&row.actor_kind).ok_or_else(|| {
        internal(&format!(
            "a stored trash item holds the actor kind {:?}",
            row.actor_kind
        ))
    })?;
    let by = match actor_kind {
        // An extension's actor keeps its namespace in the name column, as in the audit log.
        ActorKind::Extension => ActorRef {
            kind: actor_kind,
            user: None,
            name: None,
            token: None,
            token_name: None,
            namespace: row.actor_name,
        },
        _ => ActorRef {
            kind: actor_kind,
            user: row.actor_user_id,
            name: row.actor_name,
            token: row.actor_token_id,
            token_name: row.actor_token_name,
            namespace: None,
        },
    };
    let titles: BTreeMap<String, String> = serde_json::from_value(row.titles.0)
        .map_err(|error| internal(&format!("a stored trash item's titles: {error}")))?;
    Ok(TrashItem {
        seq: row.seq,
        id: row.id,
        kind,
        site_group: row.site_group,
        content_type: row.content_type,
        parent: row.parent_id,
        label: row.label,
        titles,
        search_text: row.search_text,
        child_count: u32::try_from(row.child_count).unwrap_or(0),
        trashed_at: row.trashed_at,
        purge_at: row.purge_at,
        by,
    })
}

/// The name column of an actor: an extension's namespace, else the name.
fn actor_name(by: &ActorRef) -> Option<&str> {
    match by.kind {
        ActorKind::Extension => by.namespace.as_deref(),
        _ => by.name.as_deref(),
    }
}

/// The error of a failed statement: `Unavailable` for a busy database, else `Internal`.
fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

/// An `internal` error; its cause stays in the message for the log.
fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_text_joins_the_titles_or_takes_the_filename_in_lower_case() {
        let mut titles = BTreeMap::new();
        titles.insert("demo-en".to_owned(), "Old Promo".to_owned());
        titles.insert("demo-nl".to_owned(), "Oude Actie".to_owned());

        assert_eq!(
            search_text(TrashKind::Leaf, "Old Promo", &titles),
            "old promo oude actie"
        );
        assert_eq!(
            search_text(TrashKind::Asset, "Old-Banner.JPG", &BTreeMap::new()),
            "old-banner.jpg"
        );
    }

    #[test]
    fn an_item_stays_thirty_days() {
        let at: Timestamp = "2026-11-12T10:00:00Z".parse().expect("a time");
        let purge: Timestamp = "2026-12-12T10:00:00Z".parse().expect("a time");
        assert_eq!(at + KEPT, purge);
    }
}

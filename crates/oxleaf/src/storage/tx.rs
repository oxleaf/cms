//! The transaction of one action (docs/spec/storage.md 5.1, 5.5) and its write primitives
//! (sections 6, 7, 8.7, 11.7).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::exec::{self, Exec, Shared};
use super::reads;
use super::{
    AssetSearchDoc, DocKind, Document, DraftWrite, IndexStatus, LeafSummary, NewLeaf,
    NewLocalization, NewRevision, ParentRef, PathChange, PublishFrom, Revision, RevisionMeta,
    ScanItem, ScanPage, ScanSpec, Stamp, StorageError, StorageRead, StorageStats, StoredLeaf,
    TargetRow, UsageList, UsageQuery, Variant, Version,
};
use super::{derived, drafts, maintenance, moves, revisions, trash, tree};
use crate::id::{AssetId, LeafId, RevisionId};
use crate::query::{Found, QuerySpec};
use crate::search::{AssetHit, AssetSearch, LeafHit, LeafSearch, SearchPage};

/// The transaction of one action. Reads through it see its own writes.
///
/// After [`commit`](Tx::commit) all of its writes are visible; after
/// [`rollback`](Tx::rollback), or when the `Tx` is dropped without `commit`, none of them is,
/// including rows other modules wrote through the same transaction (5.5 rule 2). A `Tx` opens no
/// other transaction and offers no savepoint (rule 4).
pub struct Tx {
    // Reads of `StorageRead` take `&self`, writes `&mut self`: the state sits behind an async
    // lock that the writes pass by with `get_mut`.
    state: Mutex<TxState>,
}

struct TxState {
    // Dropped in this order: the framework transaction (which rolls back when it was not
    // committed), then the SQLite write lock.
    handle: exec::Transaction,
    shared: Arc<Shared>,
    write_lock: Option<OwnedMutexGuard<()>>,
    /// A write marked index scopes stale (`rename_content_type`): after the commit this process
    /// forgets which scopes it found current, so no query it answers relies on the old state.
    forget_scopes: bool,
}

impl fmt::Debug for Tx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tx")
    }
}

impl Tx {
    /// A `Tx` over an open framework transaction. On SQLite it holds the process-wide write lock
    /// of its database until it ends (5.5 rule 8).
    #[allow(dead_code, reason = "used only with a database feature")]
    pub(crate) fn new(
        handle: exec::Transaction,
        shared: Arc<Shared>,
        write_lock: Option<OwnedMutexGuard<()>>,
    ) -> Tx {
        Tx {
            state: Mutex::new(TxState {
                handle,
                shared,
                write_lock,
                forget_scopes: false,
            }),
        }
    }

    /// Commits every write of the transaction.
    ///
    /// # Errors
    ///
    /// `Busy` for a serialization failure at commit, `Database` for any other failure.
    pub async fn commit(self) -> Result<(), StorageError> {
        let TxState {
            handle,
            shared,
            write_lock,
            forget_scopes,
        } = self.state.into_inner();
        let result = exec::commit(handle).await;
        drop(write_lock);
        if forget_scopes && result.is_ok() {
            shared.current_scopes.forget();
        }
        result
    }

    /// Rolls every write of the transaction back.
    ///
    /// # Errors
    ///
    /// `Database` when the database cannot roll back.
    pub async fn rollback(self) -> Result<(), StorageError> {
        let TxState {
            handle, write_lock, ..
        } = self.state.into_inner();
        let result = exec::rollback(handle).await;
        drop(write_lock);
        result
    }

    /// The framework's transaction handle, so that the other modules write their tables (users,
    /// tokens, the audit log, asset metadata, redirects, schedules, the trash) in the same
    /// database transaction (5.1, FA-1). Framework code joins it with the handle
    /// (`db::query!(tx, …)`, `tx.query(…)`) or inside `AnyTransaction::scope`. Not public API.
    #[allow(dead_code, reason = "the modules of later slices write through it")]
    pub(crate) fn db(&mut self) -> &mut exec::Transaction {
        &mut self.state.get_mut().handle
    }

    /// What the storage handle and its transactions share: the schema description, the sites,
    /// the index plan and the clock (for `rebuild`, which works through transactions only).
    pub(crate) fn shared(&mut self) -> Arc<Shared> {
        Arc::clone(&self.state.get_mut().shared)
    }

    /// Runs storage's own statements inside the transaction.
    pub(crate) fn exec(&mut self) -> Exec<'_> {
        let state = self.state.get_mut();
        Exec::transaction(&mut state.handle, &state.shared)
    }

    /// Runs another module's statements inside the transaction: the users, sessions and other
    /// tables of the auth module (docs/spec/editorial-access.md 11.1). They are not storage's
    /// own, so `Storage::statements_executed` does not count them (13.2). `Exec::backend` and
    /// `Exec::shared` give the forms that differ per database, the clock, the sites and the
    /// roles.
    pub(crate) fn framework(&mut self) -> Exec<'_> {
        let state = self.state.get_mut();
        Exec::uncounted_transaction(&mut state.handle, &state.shared)
    }
}

// --- The tree and localizations (section 6) ------------------------------------------------------

impl Tx {
    /// Creates a leaf with a placeholder row per site of its group (6.2).
    ///
    /// # Errors
    ///
    /// `UnknownSite`, `UnknownContentType`, `NotFound`, `Trashed`, `CrossGroup`, `TooDeep`,
    /// `PathTaken`, in that order of checks.
    pub async fn create_leaf(&mut self, new: NewLeaf) -> Result<(), StorageError> {
        tree::create_leaf(&mut self.exec(), new).await
    }

    /// Turns a placeholder into a localization with its first working draft (6.2).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `UnknownSite`, `AlreadyLocalized`, `ParentNotLocalized`,
    /// `InvalidSlug`, `InvalidDocument`, `DocumentTooLarge`, `PathTooLong`, `PathTaken`.
    pub async fn create_localization(
        &mut self,
        leaf: LeafId,
        site: &str,
        new: NewLocalization,
    ) -> Result<Version, StorageError> {
        tree::create_localization(&mut self.exec(), leaf, site, new).await
    }

    /// Sets the effective slug and recomputes the paths below it on that site (6.3).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`, `InvalidSlug`, `PathTooLong`, `PathTaken`.
    pub async fn set_slug(
        &mut self,
        leaf: LeafId,
        site: &str,
        slug: &str,
        stamp: Stamp,
    ) -> Result<Vec<PathChange>, StorageError> {
        moves::set_slug(&mut self.exec(), leaf, site, slug, stamp).await
    }

    /// Switches the leaf's own state on a site (6.4).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`.
    pub async fn set_enabled(
        &mut self,
        leaf: LeafId,
        site: &str,
        enabled: bool,
        stamp: Stamp,
    ) -> Result<(), StorageError> {
        moves::set_enabled(&mut self.exec(), leaf, site, enabled, stamp).await
    }

    /// Moves a leaf with its subtree (6.6).
    ///
    /// # Errors
    ///
    /// The integrity checks of 6.6, in their order.
    pub async fn move_leaf(
        &mut self,
        leaf: LeafId,
        to: ParentRef,
        index: Option<u32>,
        stamp: Stamp,
    ) -> Result<Vec<PathChange>, StorageError> {
        moves::move_leaf(&mut self.exec(), leaf, to, index, stamp).await
    }

    /// Moves a leaf among its current siblings (6.6).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`.
    pub async fn reorder(
        &mut self,
        leaf: LeafId,
        index: u32,
        stamp: Stamp,
    ) -> Result<(), StorageError> {
        moves::reorder(&mut self.exec(), leaf, index, stamp).await
    }

    /// Moves a leaf and its subtree to the trash as one trash item. Returns the leaves that
    /// entered the trash (6.7).
    ///
    /// # Errors
    ///
    /// `NotFound`; `Trashed` when the leaf is already in the trash.
    pub async fn trash(&mut self, leaf: LeafId, stamp: Stamp) -> Result<Vec<LeafId>, StorageError> {
        trash::trash(&mut self.exec(), leaf, stamp).await
    }

    /// Brings a trash item back. Returns the restored leaves (6.7).
    ///
    /// # Errors
    ///
    /// `NotFound`, `ParentTrashed`, `PathTaken`.
    pub async fn restore(
        &mut self,
        item: LeafId,
        stamp: Stamp,
    ) -> Result<Vec<LeafId>, StorageError> {
        trash::restore(&mut self.exec(), item, stamp).await
    }

    /// Removes a trash item permanently, with every leaf below it. Returns the removed leaves
    /// (6.7).
    ///
    /// # Errors
    ///
    /// `NotFound` unless `item` is a trash item's root.
    pub async fn purge(&mut self, item: LeafId) -> Result<Vec<LeafId>, StorageError> {
        trash::purge(&mut self.exec(), item).await
    }
}

// --- Documents and revisions (section 7) ---------------------------------------------------------

impl Tx {
    /// Replaces the working draft of a leaf on a site (7.1). Returns the new version.
    ///
    /// # Errors
    ///
    /// `InvalidDocument`, `DocumentTooLarge`, `NotFound`, `Trashed`, `NotLocalized`, `Stale`.
    pub async fn write_draft(
        &mut self,
        leaf: LeafId,
        site: &str,
        write: DraftWrite,
    ) -> Result<Version, StorageError> {
        let mut written =
            drafts::write(&mut self.exec(), leaf, vec![(site.to_owned(), write)]).await?;
        written
            .pop()
            .map(|(_, version)| version)
            .ok_or_else(|| StorageError::Database {
                message: "a draft write returned no version".to_owned(),
            })
    }

    /// Writes several sites of one leaf as one step, in ascending site handle order; all or
    /// nothing (7.1).
    ///
    /// # Errors
    ///
    /// The first failing site's error; no site is written.
    pub async fn write_drafts(
        &mut self,
        leaf: LeafId,
        writes: Vec<(String, DraftWrite)>,
    ) -> Result<Vec<(String, Version)>, StorageError> {
        drafts::write(&mut self.exec(), leaf, writes).await
    }

    /// Compares the version of a working draft without writing (7.1).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`, `Stale`.
    pub async fn check_version(
        &mut self,
        leaf: LeafId,
        site: &str,
        expected: Version,
    ) -> Result<(), StorageError> {
        drafts::check_version(&mut self.exec(), leaf, site, expected).await
    }

    /// Copies the working draft or the scheduled snapshot to the live version (7.2).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`, `NoScheduledSnapshot`.
    pub async fn publish(
        &mut self,
        leaf: LeafId,
        site: &str,
        from: PublishFrom,
        stamp: Stamp,
    ) -> Result<(), StorageError> {
        drafts::publish(&mut self.exec(), leaf, site, from, stamp).await
    }

    /// Deletes the live version and its derived rows (7.2).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`.
    pub async fn unpublish(
        &mut self,
        leaf: LeafId,
        site: &str,
        stamp: Stamp,
    ) -> Result<(), StorageError> {
        drafts::unpublish(&mut self.exec(), leaf, site, stamp).await
    }

    /// Copies the working draft to the scheduled snapshot (7.3).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`.
    pub async fn snapshot_scheduled(
        &mut self,
        leaf: LeafId,
        site: &str,
        stamp: Stamp,
    ) -> Result<(), StorageError> {
        drafts::snapshot_scheduled(&mut self.exec(), leaf, site, stamp).await
    }

    /// Deletes the scheduled snapshot; returns whether there was one (7.3).
    ///
    /// # Errors
    ///
    /// `NotFound`, `Trashed`, `NotLocalized`.
    pub async fn clear_scheduled(
        &mut self,
        leaf: LeafId,
        site: &str,
    ) -> Result<bool, StorageError> {
        drafts::clear_scheduled(&mut self.exec(), leaf, site).await
    }

    /// Stores a full copy of a stored document as the next revision; returns its number (7.4).
    ///
    /// # Errors
    ///
    /// `NotFound` when the copy does not exist; `InvalidDocument` for `DocKind::Revision`.
    pub async fn append_revision(
        &mut self,
        leaf: LeafId,
        site: &str,
        new: NewRevision,
    ) -> Result<u32, StorageError> {
        revisions::append_revision(&mut self.exec(), leaf, site, new).await
    }

    /// Overwrites the document of a revision with the current document of `from` (7.4).
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown id.
    pub async fn replace_revision(
        &mut self,
        id: RevisionId,
        from: DocKind,
        stamp: Stamp,
    ) -> Result<(), StorageError> {
        revisions::replace_revision(&mut self.exec(), id, from, stamp).await
    }

    /// Sets the revision pointer of one stored copy (`Draft`, `Live` or `Scheduled`) of a
    /// localization (7.4).
    ///
    /// # Errors
    ///
    /// `NotFound` when the copy does not exist.
    pub async fn set_revision_pointer(
        &mut self,
        leaf: LeafId,
        site: &str,
        copy: DocKind,
        number: Option<u32>,
    ) -> Result<(), StorageError> {
        revisions::set_revision_pointer(&mut self.exec(), leaf, site, copy, number).await
    }
}

// --- Content migrations (8.7) and asset search documents (11.7) ----------------------------------

impl Tx {
    /// Replaces one stored copy with a transformed document (8.7).
    ///
    /// # Errors
    ///
    /// `NotFound`, `InvalidDocument`, `DocumentTooLarge`.
    pub async fn rewrite(
        &mut self,
        item: &ScanItem,
        document: Document,
    ) -> Result<(), StorageError> {
        maintenance::rewrite(&mut self.exec(), item, document).await
    }

    /// Gives every leaf of content type `from` the handle `to`. Returns the number of leaves
    /// changed (8.7).
    ///
    /// # Errors
    ///
    /// `UnknownContentType` when `to` is not a content type of the schema description.
    pub async fn rename_content_type(&mut self, from: &str, to: &str) -> Result<u64, StorageError> {
        let changed = maintenance::rename_content_type(&mut self.exec(), from, to).await?;
        self.state.get_mut().forget_scopes = true;
        Ok(changed)
    }

    /// Inserts or replaces the search document of an asset (11.7).
    ///
    /// # Errors
    ///
    /// `Busy` or `Database`.
    pub async fn put_asset_doc(&mut self, doc: AssetSearchDoc) -> Result<(), StorageError> {
        derived::put_asset_doc(&mut self.exec(), doc).await
    }

    /// Removes the search document of an asset; no error when it is absent (11.7).
    ///
    /// # Errors
    ///
    /// `Busy` or `Database`.
    pub async fn remove_asset_doc(&mut self, asset: AssetId) -> Result<(), StorageError> {
        derived::remove_asset_doc(&mut self.exec(), asset).await
    }
}

// --- Reads through the transaction ---------------------------------------------------------------

#[async_trait]
impl StorageRead for Tx {
    async fn find(&self, spec: &QuerySpec) -> Result<Found, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::find(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            spec,
        )
        .await
    }

    async fn count(&self, spec: &QuerySpec) -> Result<u64, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::count(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            spec,
        )
        .await
    }

    async fn resolve_path(
        &self,
        site: &str,
        path: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        let mut exec = Exec::transaction(&mut state.handle, &state.shared);
        reads::resolve_path(&mut exec, site, path, variant).await
    }

    async fn load(
        &self,
        leaf: LeafId,
        site: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        let mut exec = Exec::transaction(&mut state.handle, &state.shared);
        reads::load(&mut exec, leaf, site, variant).await
    }

    async fn head(&self, leaf: LeafId, site: &str) -> Result<Option<LeafSummary>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::head(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            leaf,
            site,
        )
        .await
    }

    async fn localizations(&self, leaf: LeafId) -> Result<Vec<LeafSummary>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::localizations(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            leaf,
        )
        .await
    }

    async fn ancestors(&self, leaf: LeafId, site: &str) -> Result<Vec<LeafSummary>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::ancestors(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            leaf,
            site,
        )
        .await
    }

    async fn descendant_count(
        &self,
        leaf: LeafId,
        include_trashed: bool,
    ) -> Result<u64, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        let mut exec = Exec::transaction(&mut state.handle, &state.shared);
        reads::descendant_count(&mut exec, leaf, include_trashed).await
    }

    async fn revisions(&self, leaf: LeafId, site: &str) -> Result<Vec<RevisionMeta>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::revisions(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            leaf,
            site,
        )
        .await
    }

    async fn revision(
        &self,
        leaf: LeafId,
        site: &str,
        number: u32,
    ) -> Result<Option<Revision>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        let mut exec = Exec::transaction(&mut state.handle, &state.shared);
        reads::revision(&mut exec, leaf, site, number).await
    }

    async fn usages(&self, query: &UsageQuery) -> Result<UsageList, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::usages(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            query,
        )
        .await
    }

    async fn targets(
        &self,
        sources: &[LeafId],
        site: &str,
        variant: Variant,
    ) -> Result<Vec<TargetRow>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        let mut exec = Exec::transaction(&mut state.handle, &state.shared);
        reads::targets(&mut exec, sources, site, variant).await
    }

    async fn search_leaves(&self, spec: &LeafSearch) -> Result<SearchPage<LeafHit>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::search_leaves(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            spec,
        )
        .await
    }

    async fn search_assets(&self, spec: &AssetSearch) -> Result<Vec<AssetHit>, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::search_assets(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            spec,
        )
        .await
    }

    async fn scan(&self, spec: &ScanSpec) -> Result<ScanPage, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::scan(
            &mut Exec::transaction(&mut state.handle, &state.shared),
            spec,
        )
        .await
    }

    async fn index_status(&self) -> Result<IndexStatus, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::index_status(&mut Exec::transaction(&mut state.handle, &state.shared)).await
    }

    async fn stats(&self) -> Result<StorageStats, StorageError> {
        let mut state = self.state.lock().await;
        let state = &mut *state;
        reads::stats(&mut Exec::transaction(&mut state.handle, &state.shared)).await
    }
}

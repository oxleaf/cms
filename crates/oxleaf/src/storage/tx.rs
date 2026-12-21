//! The transaction of one action and its write primitives.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use tokio::sync::{Mutex, OwnedMutexGuard};

use laravel::db::{Connection, Transaction};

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
/// After [`commit`](Tx::commit) all of its writes are visible; after [`rollback`](Tx::rollback), or
/// when the `Tx` is dropped without `commit`, none of them is, including rows other modules wrote
/// through the same transaction. Opened inside a framework transaction of its task, it is a
/// savepoint of that transaction, and `commit` releases it. A `Tx` offers no nesting API of its
/// own.
pub struct Tx {
    // Reads of `StorageRead` take `&self`, writes `&mut self`: the state sits behind an async
    // lock that the writes pass by with `get_mut`.
    state: Mutex<TxState>,
}

struct TxState {
    // Dropped in this order: the framework transaction (which rolls back when it was not
    // committed), then the SQLite write lock.
    /// `None` while [`Tx::scope`] lends it to the framework, and after a scope was dropped before
    /// it finished, which rolled the transaction back.
    handle: Option<Transaction<'static>>,
    /// The app's default connection: while the scope runs, it joins the transaction, and the
    /// `Tx`'s statements run on it.
    connection: Connection,
    /// Whether the scope runs.
    scoped: Arc<AtomicBool>,
    shared: Arc<Shared>,
    /// The SQLite write lock of a `Tx` that is a savepoint. A `Tx` of its own leaves it to its
    /// transaction's first after-commit callback (`sqlite::begin`).
    write_lock: Option<OwnedMutexGuard<()>>,
}

impl TxState {
    /// Runs statements in the transaction: on its handle, or on the joining default connection
    /// while the scope runs. `counted`: storage's own statements.
    fn exec(&mut self, counted: bool) -> Exec<'_> {
        match (&mut self.handle, counted) {
            (Some(handle), true) => Exec::transaction(handle, &self.shared),
            (Some(handle), false) => Exec::uncounted_transaction(handle, &self.shared),
            (None, _) if !self.scoped.load(Ordering::Acquire) => Exec::ended(&self.shared, counted),
            (None, true) => Exec::connection(&self.connection, &self.shared),
            (None, false) => Exec::uncounted_connection(&self.connection, &self.shared),
        }
    }

    /// The handle, outside the scope; a `Tx` without one has ended.
    fn take_handle(&mut self) -> Result<Transaction<'static>, StorageError> {
        self.handle.take().ok_or_else(exec::ended)
    }
}

/// Marks a scope as running until it is dropped, also when its future is dropped midway.
struct Scoped(Arc<AtomicBool>);

impl Scoped {
    fn enter(flag: &Arc<AtomicBool>) -> Scoped {
        flag.store(true, Ordering::Release);
        Scoped(Arc::clone(flag))
    }
}

impl Drop for Scoped {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl fmt::Debug for Tx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tx")
    }
}

impl Tx {
    /// A `Tx` over an open framework transaction (or savepoint) of the app's default connection. On
    /// SQLite it holds the process-wide write lock of its database until it ends, a `Tx` of its own
    /// until the database has committed, before any after-commit work.
    #[allow(dead_code, reason = "used only with a database feature")]
    pub(crate) fn new(
        handle: Transaction<'static>,
        connection: Connection,
        shared: Arc<Shared>,
        write_lock: Option<OwnedMutexGuard<()>>,
    ) -> Tx {
        Tx {
            state: Mutex::new(TxState {
                handle: Some(handle),
                connection,
                scoped: Arc::default(),
                shared,
                write_lock,
            }),
        }
    }

    /// Commits every write of the transaction, or releases its savepoint.
    ///
    /// # Errors
    ///
    /// `Busy` for a serialization failure at commit, `Database` for any other failure.
    pub async fn commit(self) -> Result<(), StorageError> {
        let mut state = self.state.into_inner();
        let result = match state.take_handle() {
            Ok(handle) => exec::commit(handle).await,
            Err(ended) => Err(ended),
        };
        drop(state.write_lock.take());
        result
    }

    /// Rolls every write of the transaction back.
    ///
    /// # Errors
    ///
    /// `Database` when the database cannot roll back.
    pub async fn rollback(self) -> Result<(), StorageError> {
        let mut state = self.state.into_inner();
        let result = match state.take_handle() {
            Ok(handle) => exec::rollback(handle).await,
            Err(ended) => Err(ended),
        };
        drop(state.write_lock.take());
        result
    }

    /// Runs `f` with the `Tx` inside the scope of its framework transaction
    /// (`Transaction::scope`) and returns its result; it neither commits nor rolls back. While
    /// `f` runs, every framework query, query-builder chain and model statement of the task on the
    /// default connection, every queued job and framework event it dispatches and every
    /// `db::after_commit` it registers joins the transaction, and so do the `Tx`'s own statements.
    /// Called inside the scope, it runs `f` as it is. Not public API.
    pub(crate) async fn scope<T>(&mut self, f: impl AsyncFnOnce(&mut Tx) -> T) -> T {
        let state = self.state.get_mut();
        let Some(mut handle) = state.handle.take() else {
            return f(self).await;
        };
        let scoped = Scoped::enter(&state.scoped);
        let mut output = None;
        let entered = handle
            .scope(async |_| {
                output = Some(f(&mut *self).await);
                Ok(())
            })
            .await;
        self.state.get_mut().handle = Some(handle);
        drop(scoped);
        match (entered, output) {
            (Ok(()), Some(output)) => output,
            // The framework's scope returns only its callback's result.
            _ => unreachable!("a transaction's scope runs its callback to the end"),
        }
    }

    /// Registers `work` to run once the outermost transaction has committed; a rollback of the
    /// `Tx`, or of a transaction it is a savepoint of, discards it. The framework runs it in the
    /// context it was registered in. Not public API.
    ///
    /// # Errors
    ///
    /// `Database` when the transaction has already rolled back.
    pub(crate) async fn after_commit<F, Fut>(&mut self, work: F) -> Result<(), StorageError>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.state.get_mut().exec(false).after_commit(work).await
    }

    /// The framework's transaction handle, so that the other modules write their tables (users,
    /// tokens, the audit log, asset metadata, redirects, schedules, the trash) in the same database
    /// transaction: `db::query!(tx, …)`, `tx.query(…)`. `None` while [`scope`](Tx::scope) runs,
    /// where a framework query on the default connection joins the transaction instead. Not public
    /// API.
    #[allow(
        dead_code,
        reason = "the modules that own those tables write through it"
    )]
    pub(crate) fn db(&mut self) -> Option<&mut Transaction<'static>> {
        self.state.get_mut().handle.as_mut()
    }

    /// What the storage handle and its transactions share: the schema description, the sites,
    /// the index plan and the clock (for `rebuild`, which works through transactions only).
    pub(crate) fn shared(&mut self) -> Arc<Shared> {
        Arc::clone(&self.state.get_mut().shared)
    }

    /// Runs storage's own statements inside the transaction.
    pub(crate) fn exec(&mut self) -> Exec<'_> {
        self.state.get_mut().exec(true)
    }

    /// Runs another module's statements inside the transaction: the users, sessions and other
    /// tables of the auth module. They are not storage's own, so `Storage::statements_executed`
    /// does not count them. `Exec::backend` and `Exec::shared` give the forms that differ per
    /// database, the clock, the sites and the roles.
    pub(crate) fn framework(&mut self) -> Exec<'_> {
        self.state.get_mut().exec(false)
    }
}

impl Tx {
    /// Creates a leaf with a placeholder row per site of its group.
    ///
    /// # Errors
    ///
    /// `UnknownSite`, `UnknownContentType`, `NotFound`, `Trashed`, `CrossGroup`, `TooDeep`,
    /// `PathTaken`, in that order of checks.
    pub async fn create_leaf(&mut self, new: NewLeaf) -> Result<(), StorageError> {
        tree::create_leaf(&mut self.exec(), new).await
    }

    /// Turns a placeholder into a localization with its first working draft.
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

    /// Sets the effective slug and recomputes the paths below it on that site.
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

    /// Switches the leaf's own state on a site.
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

    /// Moves a leaf with its subtree.
    ///
    /// # Errors
    ///
    /// In this order: `NotFound`, `Trashed`, `CrossGroup`, `AreaMismatch`, `CycleMove`, `TooDeep`,
    /// `ParentNotLocalized`, `PathTooLong`, `PathTaken`.
    pub async fn move_leaf(
        &mut self,
        leaf: LeafId,
        to: ParentRef,
        index: Option<u32>,
        stamp: Stamp,
    ) -> Result<Vec<PathChange>, StorageError> {
        moves::move_leaf(&mut self.exec(), leaf, to, index, stamp).await
    }

    /// Moves a leaf among its current siblings.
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

    /// Moves a leaf and its subtree to the trash as one trash item. Returns the leaves that entered
    /// the trash.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Trashed` when the leaf is already in the trash.
    pub async fn trash(&mut self, leaf: LeafId, stamp: Stamp) -> Result<Vec<LeafId>, StorageError> {
        trash::trash(&mut self.exec(), leaf, stamp).await
    }

    /// Brings a trash item back. Returns the restored leaves.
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

    /// Removes a trash item permanently, with every leaf below it. Returns the removed leaves.
    ///
    /// # Errors
    ///
    /// `NotFound` unless `item` is a trash item's root.
    pub async fn purge(&mut self, item: LeafId) -> Result<Vec<LeafId>, StorageError> {
        trash::purge(&mut self.exec(), item).await
    }
}

impl Tx {
    /// Replaces the working draft of a leaf on a site. Returns the new version.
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
    /// nothing.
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

    /// Compares the version of a working draft without writing.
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

    /// Takes the row locks of every localization row of a leaf, placeholders included, in
    /// ascending site handle order, and holds them until the `Tx` ends. On Postgres it is one
    /// `SELECT … FOR UPDATE` ordered by the site handle; on SQLite the `Tx` is the one writer
    /// already, so it only confirms that the leaf exists. Changes no row and no version.
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown leaf.
    pub async fn lock_drafts(&mut self, leaf: LeafId) -> Result<(), StorageError> {
        drafts::lock(&mut self.exec(), leaf).await
    }

    /// Copies the working draft or the scheduled snapshot to the live version.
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

    /// Deletes the live version and its derived rows.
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

    /// Copies the working draft to the scheduled snapshot.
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

    /// The document of the scheduled snapshot, or `None` without one: what a scheduled publish
    /// validates before it goes live.
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown leaf or a site outside its group.
    pub(crate) async fn scheduled_snapshot(
        &mut self,
        leaf: LeafId,
        site: &str,
    ) -> Result<Option<Document>, StorageError> {
        drafts::scheduled_snapshot(&mut self.exec(), leaf, site).await
    }

    /// Deletes the scheduled snapshot; returns whether there was one.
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

    /// Stores a full copy of a stored document as the next revision; returns its number.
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

    /// Overwrites the document of a revision with the current document of `from`.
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
    /// localization.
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

    /// The metadata of the newest revision of a leaf on a site, without its document, or `None`
    /// for a localization without revisions: what the editorial workflow decides on before it
    /// writes a revision.
    ///
    /// # Errors
    ///
    /// `Database` when the read fails.
    pub(crate) async fn newest_revision(
        &mut self,
        leaf: LeafId,
        site: &str,
    ) -> Result<Option<RevisionMeta>, StorageError> {
        reads::newest_revision(&mut self.exec(), leaf, site).await
    }

    /// The content types of the stored leaves as the transaction sees them, the trash included,
    /// ascending: what a content migration scans, a handle the schema no longer declares included.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the read fails.
    pub(crate) async fn stored_content_types(&mut self) -> Result<Vec<String>, StorageError> {
        maintenance::stored_content_types(&mut self.exec()).await
    }
}

impl Tx {
    /// Replaces one stored copy with a transformed document.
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
    /// changed.
    ///
    /// # Errors
    ///
    /// `UnknownContentType` when `to` is not a content type of the schema description.
    pub async fn rename_content_type(&mut self, from: &str, to: &str) -> Result<u64, StorageError> {
        let changed = maintenance::rename_content_type(&mut self.exec(), from, to).await?;
        // The write forgot which scopes this process found current; a read beside the transaction
        // may have found them current again before it commits.
        let known = self.state.get_mut().shared.current_scopes.clone();
        self.after_commit(move || async move {
            known.forget();
            Ok(())
        })
        .await?;
        Ok(changed)
    }

    /// Inserts or replaces the search document of an asset.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database`.
    pub async fn put_asset_doc(&mut self, doc: AssetSearchDoc) -> Result<(), StorageError> {
        derived::put_asset_doc(&mut self.exec(), doc).await
    }

    /// Removes the search document of an asset; no error when it is absent.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database`.
    pub async fn remove_asset_doc(&mut self, asset: AssetId) -> Result<(), StorageError> {
        derived::remove_asset_doc(&mut self.exec(), asset).await
    }
}

#[async_trait]
impl StorageRead for Tx {
    async fn find(&self, spec: &QuerySpec) -> Result<Found, StorageError> {
        let mut state = self.state.lock().await;
        reads::find(&mut state.exec(true), spec).await
    }

    async fn count(&self, spec: &QuerySpec) -> Result<u64, StorageError> {
        let mut state = self.state.lock().await;
        reads::count(&mut state.exec(true), spec).await
    }

    async fn resolve_path(
        &self,
        site: &str,
        path: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError> {
        let mut state = self.state.lock().await;
        let mut exec = state.exec(true);
        reads::resolve_path(&mut exec, site, path, variant).await
    }

    async fn resolve_paths(
        &self,
        site: &str,
        paths: &[&str],
        variant: Variant,
    ) -> Result<Vec<StoredLeaf>, StorageError> {
        let mut state = self.state.lock().await;
        reads::resolve_paths(&mut state.exec(true), site, paths, variant).await
    }

    async fn load(
        &self,
        leaf: LeafId,
        site: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError> {
        let mut state = self.state.lock().await;
        let mut exec = state.exec(true);
        reads::load(&mut exec, leaf, site, variant).await
    }

    async fn head(&self, leaf: LeafId, site: &str) -> Result<Option<LeafSummary>, StorageError> {
        let mut state = self.state.lock().await;
        reads::head(&mut state.exec(true), leaf, site).await
    }

    async fn localizations(&self, leaf: LeafId) -> Result<Vec<LeafSummary>, StorageError> {
        let mut state = self.state.lock().await;
        reads::localizations(&mut state.exec(true), leaf).await
    }

    async fn ancestors(&self, leaf: LeafId, site: &str) -> Result<Vec<LeafSummary>, StorageError> {
        let mut state = self.state.lock().await;
        reads::ancestors(&mut state.exec(true), leaf, site).await
    }

    async fn descendant_count(
        &self,
        leaf: LeafId,
        include_trashed: bool,
    ) -> Result<u64, StorageError> {
        let mut state = self.state.lock().await;
        let mut exec = state.exec(true);
        reads::descendant_count(&mut exec, leaf, include_trashed).await
    }

    async fn revisions(&self, leaf: LeafId, site: &str) -> Result<Vec<RevisionMeta>, StorageError> {
        let mut state = self.state.lock().await;
        reads::revisions(&mut state.exec(true), leaf, site).await
    }

    async fn revision(
        &self,
        leaf: LeafId,
        site: &str,
        number: u32,
    ) -> Result<Option<Revision>, StorageError> {
        let mut state = self.state.lock().await;
        let mut exec = state.exec(true);
        reads::revision(&mut exec, leaf, site, number).await
    }

    async fn usages(&self, query: &UsageQuery) -> Result<UsageList, StorageError> {
        let mut state = self.state.lock().await;
        reads::usages(&mut state.exec(true), query).await
    }

    async fn targets(
        &self,
        sources: &[LeafId],
        site: &str,
        variant: Variant,
    ) -> Result<Vec<TargetRow>, StorageError> {
        let mut state = self.state.lock().await;
        let mut exec = state.exec(true);
        reads::targets(&mut exec, sources, site, variant).await
    }

    async fn search_leaves(&self, spec: &LeafSearch) -> Result<SearchPage<LeafHit>, StorageError> {
        let mut state = self.state.lock().await;
        reads::search_leaves(&mut state.exec(true), spec).await
    }

    async fn search_assets(&self, spec: &AssetSearch) -> Result<Vec<AssetHit>, StorageError> {
        let mut state = self.state.lock().await;
        reads::search_assets(&mut state.exec(true), spec).await
    }

    async fn scan(&self, spec: &ScanSpec) -> Result<ScanPage, StorageError> {
        let mut state = self.state.lock().await;
        reads::scan(&mut state.exec(true), spec).await
    }

    async fn index_status(&self) -> Result<IndexStatus, StorageError> {
        let mut state = self.state.lock().await;
        reads::index_status(&mut state.exec(true)).await
    }

    async fn stats(&self) -> Result<StorageStats, StorageError> {
        let mut state = self.state.lock().await;
        reads::stats(&mut state.exec(true)).await
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use crate::storage::StorageError;
    use crate::testing::TestApp;

    /// A `Tx` whose scope was dropped before it finished has ended: dropping the scope rolled its
    /// transaction back, and every later statement, `commit` and `rollback` fails with `Database`,
    /// so nothing of it runs outside the transaction.
    #[laravel::test]
    async fn a_tx_whose_scope_was_dropped_midway_fails_its_statements_commit_and_rollback() {
        let app = TestApp::builder()
            .configure(|ox| {
                ox.site_group("main", |group| {
                    group.site("main-en", |site| site.locale("en"));
                });
                ox.role(crate::testing::admin_role());
            })
            .build()
            .await;
        let storage = app.storage();

        for commit in [true, false] {
            let mut tx = storage.begin().await.expect("a transaction");
            let (inserted, wait) = tokio::sync::oneshot::channel();
            let scope = tx.scope(async move |tx| {
                tx.exec()
                    .execute(
                        "INSERT INTO oxleaf_trees (site_group, tree_version) VALUES ('main', 1)",
                        Vec::new(),
                    )
                    .await
                    .expect("inserted");
                let _ = inserted.send(());
                std::future::pending::<()>().await;
            });
            tokio::select! {
                () = scope => unreachable!("the scope never finishes"),
                sent = wait => sent.expect("the scope wrote its row before it was dropped"),
            }

            let statement = tx.exec().execute("SELECT 1", Vec::new()).await;
            let ended = if commit {
                tx.commit().await
            } else {
                tx.rollback().await
            };

            assert!(
                matches!(statement, Err(StorageError::Database { .. })),
                "{statement:?}"
            );
            assert!(
                matches!(ended, Err(StorageError::Database { .. })),
                "commit {commit}: {ended:?}"
            );
            assert_eq!(app.database().count("oxleaf_trees").await, 0);
        }
    }
}

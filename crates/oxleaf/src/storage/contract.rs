//! The storage contract: `StorageRead`, `Storage` and their two implementations' common surface.
//! `Tx` is in `tx.rs`.

use async_trait::async_trait;

use super::{
    Backend, IndexStatus, LeafSummary, Revision, RevisionMeta, ScanPage, ScanSpec, StorageError,
    StorageStats, StoredLeaf, TargetRow, Tx, UsageList, UsageQuery, Variant,
};
use crate::id::LeafId;
use crate::query::{Found, QuerySpec};
use crate::search::{AssetHit, AssetSearch, LeafHit, LeafSearch, SearchPage};

/// The read half of the storage contract. The storage handle reads committed state, or the state of
/// the framework transaction its task runs in; a [`Tx`] reads its own writes.
#[async_trait]
pub trait StorageRead: Send + Sync {
    /// The leaves a query finds on its site, outside the trash: their summaries and, with
    /// `Load::Documents`, the documents of the variant read. The query is checked completely
    /// before any statement runs.
    ///
    /// # Errors
    ///
    /// `Query` for a query its checks refuse, `UnknownSite` and `UnknownContentType` for handles
    /// the app does not know, and `Busy` or `Database` when the database fails.
    async fn find(&self, spec: &QuerySpec) -> Result<Found, StorageError>;
    /// The number of leaves `find` would return, ignoring order, limit and offset.
    ///
    /// # Errors
    ///
    /// As [`find`](StorageRead::find).
    async fn count(&self, spec: &QuerySpec) -> Result<u64, StorageError>;
    /// The leaf at a path on a site with the document of `variant`, or `None`. `path` is the path
    /// within the site, compared exactly. A live read finds only an enabled, reachable leaf with a
    /// live version; a leaf in the trash is never found.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn resolve_path(
        &self,
        site: &str,
        path: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError>;
    /// The distinct paths that resolve on one site, with the visibility rules of
    /// [`resolve_path`](StorageRead::resolve_path). Results are in no particular order.
    /// Both built-in backends read the paths in batches.
    ///
    /// # Errors
    ///
    /// As [`resolve_path`](StorageRead::resolve_path).
    async fn resolve_paths(
        &self,
        site: &str,
        paths: &[&str],
        variant: Variant,
    ) -> Result<Vec<StoredLeaf>, StorageError> {
        let mut leaves = Vec::new();
        for path in paths
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
        {
            if let Some(leaf) = self.resolve_path(site, path, variant).await? {
                leaves.push(leaf);
            }
        }
        Ok(leaves)
    }
    /// One leaf on a site with the document of `variant`, or `None`, with the visibility rules of
    /// [`resolve_path`](StorageRead::resolve_path).
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn load(
        &self,
        leaf: LeafId,
        site: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError>;
    /// The summary of a leaf on a site, a placeholder or a leaf in the trash included, or `None`
    /// when the leaf has no row there.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn head(&self, leaf: LeafId, site: &str) -> Result<Option<LeafSummary>, StorageError>;
    /// The summary of a leaf on every site of its group, placeholders included, in the group's
    /// site order; empty for an unknown leaf. Also answers for a leaf in the trash.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn localizations(&self, leaf: LeafId) -> Result<Vec<LeafSummary>, StorageError>;
    /// The ancestors of a leaf on a site, from the top down, without the leaf itself, the `/_data`
    /// system node or leaves in the trash.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn ancestors(&self, leaf: LeafId, site: &str) -> Result<Vec<LeafSummary>, StorageError>;
    /// The number of leaves below a leaf at any depth; leaves in the trash count only with
    /// `include_trashed`.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn descendant_count(
        &self,
        leaf: LeafId,
        include_trashed: bool,
    ) -> Result<u64, StorageError>;
    /// The metadata of every revision of a leaf on a site, highest number first.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn revisions(&self, leaf: LeafId, site: &str) -> Result<Vec<RevisionMeta>, StorageError>;
    /// One revision of a leaf on a site by its number, with its document, or `None`.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn revision(
        &self,
        leaf: LeafId,
        site: &str,
        number: u32,
    ) -> Result<Option<Revision>, StorageError>;
    /// Where a target is used: the pairs of source leaf and site whose working draft or live
    /// version refers to it, without sources in the trash.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn usages(&self, query: &UsageQuery) -> Result<UsageList, StorageError>;
    /// The distinct targets of the documents of `sources` on a site for one variant, ordered by
    /// the position of the source in `sources`; a source in the trash gives nothing.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn targets(
        &self,
        sources: &[LeafId],
        site: &str,
        variant: Variant,
    ) -> Result<Vec<TargetRow>, StorageError>;
    /// The working drafts of leaves that match an admin search, in rank order, one page at a
    /// time.
    ///
    /// # Errors
    ///
    /// `UnknownSite` and `UnknownContentType` for handles the app does not know, `Query` for a
    /// limit out of range or a query string that is too long, and `Busy` or `Database` when the
    /// database fails.
    async fn search_leaves(&self, spec: &LeafSearch) -> Result<SearchPage<LeafHit>, StorageError>;
    /// The assets that match an admin search, in rank order.
    ///
    /// # Errors
    ///
    /// `Query` for a query string that is too long, and `Busy` or `Database` when the database
    /// fails.
    async fn search_assets(&self, spec: &AssetSearch) -> Result<Vec<AssetHit>, StorageError>;
    /// One page of the stored copies of a content type's leaves, the trash included, for content
    /// migrations. Following `next` until it is `None` returns every copy once.
    ///
    /// # Errors
    ///
    /// `Query` for a limit out of range, and `Busy` or `Database` when the database fails.
    async fn scan(&self, spec: &ScanSpec) -> Result<ScanPage, StorageError>;
    /// Which content types and whether the site layout have stale derived rows, which an index
    /// rebuild brings up to date.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn index_status(&self) -> Result<IndexStatus, StorageError>;
    /// What storage holds, computed with aggregate statements only.
    ///
    /// # Errors
    ///
    /// `Busy` or `Database` when the database fails.
    async fn stats(&self) -> Result<StorageStats, StorageError>;
}

/// The storage handle: one per app, registered by `OxleafServiceProvider` as an
/// `Arc<dyn Storage>` singleton, and injected into handlers, commands and jobs.
#[async_trait]
pub trait Storage: StorageRead + 'static {
    /// The database this handle runs on.
    fn backend(&self) -> Backend;
    /// Opens the one transaction of an action.
    async fn begin(&self) -> Result<Tx, StorageError>;
    /// The number of SQL statements this handle and its transactions have executed since boot.
    /// `BEGIN` and `COMMIT` are not counted.
    fn statements_executed(&self) -> u64;
}

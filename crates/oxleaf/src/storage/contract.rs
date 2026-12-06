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
    async fn find(&self, spec: &QuerySpec) -> Result<Found, StorageError>;
    async fn count(&self, spec: &QuerySpec) -> Result<u64, StorageError>;
    async fn resolve_path(
        &self,
        site: &str,
        path: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError>;
    async fn load(
        &self,
        leaf: LeafId,
        site: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError>;
    async fn head(&self, leaf: LeafId, site: &str) -> Result<Option<LeafSummary>, StorageError>;
    async fn localizations(&self, leaf: LeafId) -> Result<Vec<LeafSummary>, StorageError>;
    async fn ancestors(&self, leaf: LeafId, site: &str) -> Result<Vec<LeafSummary>, StorageError>;
    async fn descendant_count(
        &self,
        leaf: LeafId,
        include_trashed: bool,
    ) -> Result<u64, StorageError>;
    async fn revisions(&self, leaf: LeafId, site: &str) -> Result<Vec<RevisionMeta>, StorageError>;
    async fn revision(
        &self,
        leaf: LeafId,
        site: &str,
        number: u32,
    ) -> Result<Option<Revision>, StorageError>;
    async fn usages(&self, query: &UsageQuery) -> Result<UsageList, StorageError>;
    async fn targets(
        &self,
        sources: &[LeafId],
        site: &str,
        variant: Variant,
    ) -> Result<Vec<TargetRow>, StorageError>;
    async fn search_leaves(&self, spec: &LeafSearch) -> Result<SearchPage<LeafHit>, StorageError>;
    async fn search_assets(&self, spec: &AssetSearch) -> Result<Vec<AssetHit>, StorageError>;
    async fn scan(&self, spec: &ScanSpec) -> Result<ScanPage, StorageError>;
    async fn index_status(&self) -> Result<IndexStatus, StorageError>;
    async fn stats(&self) -> Result<StorageStats, StorageError>;
}

/// The storage handle: one per app, registered by `OxleafServiceProvider` as an
/// `Arc<dyn Storage>` singleton, and injected into handlers, commands and jobs.
#[async_trait]
pub trait Storage: StorageRead + 'static {
    fn backend(&self) -> Backend;
    /// Opens the one transaction of an action.
    async fn begin(&self) -> Result<Tx, StorageError>;
    /// The number of SQL statements this handle and its transactions have executed since boot.
    /// `BEGIN` and `COMMIT` are not counted.
    fn statements_executed(&self) -> u64;
}

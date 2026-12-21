//! The storage handle: the `Arc<dyn Storage>` of an app, over its default connection.
//!
//! Both implementations share it; what differs per database (the version check, how a
//! transaction begins, the SQLite write lock) is in `postgres/` and `sqlite/`.
//!
//! Its reads and `begin` join a framework transaction that their task has open on the default
//! connection, as every framework query does: a read there sees that transaction's state, and
//! `begin` opens a savepoint of it.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::OnceCell;

use laravel::db::Connection;

use super::exec::{Exec, Shared};
use super::reads;
use super::{
    Backend, IndexStatus, LeafSummary, Revision, RevisionMeta, ScanPage, ScanSpec, Storage,
    StorageError, StorageRead, StorageStats, StoredLeaf, TargetRow, Tx, UsageList, UsageQuery,
    Variant,
};
use crate::auth::Roles;
use crate::clock::Clock;
use crate::id::LeafId;
use crate::query::{Found, QuerySpec};
use crate::schema::SchemaDescription;
use crate::search::{AssetHit, AssetSearch, LeafHit, LeafSearch, SearchPage};
use crate::site::SiteRegistry;

pub(crate) struct Handle {
    shared: Arc<Shared>,
    /// The default connection.
    connection: Connection,
    engine: Engine,
    /// Set once the database's version was found supported. The check runs on first use, not at
    /// boot, so that `migrate` runs before the database is reachable.
    supported: OnceCell<()>,
}

enum Engine {
    #[cfg(feature = "postgres")]
    Postgres,
    #[cfg(feature = "sqlite")]
    Sqlite(Arc<tokio::sync::Mutex<()>>),
}

impl Handle {
    /// The handle of a backend on the app's default connection.
    pub(crate) fn open(
        backend: Backend,
        connection: Connection,
        schema: Arc<SchemaDescription>,
        sites: Arc<SiteRegistry>,
        clock: Arc<dyn Clock>,
        roles: Arc<Roles>,
    ) -> Result<Handle, StorageError> {
        let engine = match backend {
            #[cfg(feature = "postgres")]
            Backend::Postgres => Engine::Postgres,
            #[cfg(feature = "sqlite")]
            Backend::Sqlite => Engine::Sqlite(super::sqlite::write_lock(&connection)),
            #[allow(
                unreachable_patterns,
                reason = "reachable when a database feature is off"
            )]
            other => {
                return Err(StorageError::UnsupportedDatabase {
                    driver: other.as_str().to_owned(),
                });
            }
        };
        Ok(Handle {
            shared: Arc::new(Shared::new(backend, schema, sites, clock, roles)),
            connection,
            engine,
            supported: OnceCell::new(),
        })
    }

    /// Refuses a Postgres older than 16 and a SQLite older than 3.35 or without FTS5. The check
    /// is storage's bookkeeping, not counted.
    async fn ready(&self) -> Result<(), StorageError> {
        self.supported
            .get_or_try_init(|| async {
                let mut exec = self.exec();
                let mut exec = exec.uncounted();
                match &self.engine {
                    #[cfg(feature = "postgres")]
                    Engine::Postgres => super::postgres::check_version(&mut exec).await,
                    #[cfg(feature = "sqlite")]
                    Engine::Sqlite(_) => super::sqlite::check_version(&mut exec).await,
                }
            })
            .await?;
        Ok(())
    }

    fn exec(&self) -> Exec<'_> {
        Exec::connection(&self.connection, &self.shared)
    }
}

#[async_trait]
impl Storage for Handle {
    fn backend(&self) -> Backend {
        self.shared.backend
    }

    async fn begin(&self) -> Result<Tx, StorageError> {
        self.ready().await?;
        let shared = Arc::clone(&self.shared);
        match &self.engine {
            #[cfg(feature = "postgres")]
            Engine::Postgres => {
                let transaction = super::postgres::begin(&self.connection).await?;
                Ok(Tx::new(transaction, self.connection.clone(), shared, None))
            }
            #[cfg(feature = "sqlite")]
            Engine::Sqlite(lock) => {
                let (transaction, guard) = super::sqlite::begin(&self.connection, lock).await?;
                Ok(Tx::new(transaction, self.connection.clone(), shared, guard))
            }
        }
    }

    fn statements_executed(&self) -> u64 {
        self.shared.statements()
    }
}

#[async_trait]
impl StorageRead for Handle {
    async fn find(&self, spec: &QuerySpec) -> Result<Found, StorageError> {
        self.ready().await?;
        reads::find(&mut self.exec(), spec).await
    }

    async fn count(&self, spec: &QuerySpec) -> Result<u64, StorageError> {
        self.ready().await?;
        reads::count(&mut self.exec(), spec).await
    }

    async fn resolve_path(
        &self,
        site: &str,
        path: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError> {
        self.ready().await?;
        reads::resolve_path(&mut self.exec(), site, path, variant).await
    }

    async fn resolve_paths(
        &self,
        site: &str,
        paths: &[&str],
        variant: Variant,
    ) -> Result<Vec<StoredLeaf>, StorageError> {
        self.ready().await?;
        reads::resolve_paths(&mut self.exec(), site, paths, variant).await
    }

    async fn load(
        &self,
        leaf: LeafId,
        site: &str,
        variant: Variant,
    ) -> Result<Option<StoredLeaf>, StorageError> {
        self.ready().await?;
        reads::load(&mut self.exec(), leaf, site, variant).await
    }

    async fn head(&self, leaf: LeafId, site: &str) -> Result<Option<LeafSummary>, StorageError> {
        self.ready().await?;
        reads::head(&mut self.exec(), leaf, site).await
    }

    async fn localizations(&self, leaf: LeafId) -> Result<Vec<LeafSummary>, StorageError> {
        self.ready().await?;
        reads::localizations(&mut self.exec(), leaf).await
    }

    async fn ancestors(&self, leaf: LeafId, site: &str) -> Result<Vec<LeafSummary>, StorageError> {
        self.ready().await?;
        reads::ancestors(&mut self.exec(), leaf, site).await
    }

    async fn descendant_count(
        &self,
        leaf: LeafId,
        include_trashed: bool,
    ) -> Result<u64, StorageError> {
        self.ready().await?;
        reads::descendant_count(&mut self.exec(), leaf, include_trashed).await
    }

    async fn revisions(&self, leaf: LeafId, site: &str) -> Result<Vec<RevisionMeta>, StorageError> {
        self.ready().await?;
        reads::revisions(&mut self.exec(), leaf, site).await
    }

    async fn revision(
        &self,
        leaf: LeafId,
        site: &str,
        number: u32,
    ) -> Result<Option<Revision>, StorageError> {
        self.ready().await?;
        reads::revision(&mut self.exec(), leaf, site, number).await
    }

    async fn usages(&self, query: &UsageQuery) -> Result<UsageList, StorageError> {
        self.ready().await?;
        reads::usages(&mut self.exec(), query).await
    }

    async fn targets(
        &self,
        sources: &[LeafId],
        site: &str,
        variant: Variant,
    ) -> Result<Vec<TargetRow>, StorageError> {
        self.ready().await?;
        reads::targets(&mut self.exec(), sources, site, variant).await
    }

    async fn search_leaves(&self, spec: &LeafSearch) -> Result<SearchPage<LeafHit>, StorageError> {
        self.ready().await?;
        reads::search_leaves(&mut self.exec(), spec).await
    }

    async fn search_assets(&self, spec: &AssetSearch) -> Result<Vec<AssetHit>, StorageError> {
        self.ready().await?;
        reads::search_assets(&mut self.exec(), spec).await
    }

    async fn scan(&self, spec: &ScanSpec) -> Result<ScanPage, StorageError> {
        self.ready().await?;
        reads::scan(&mut self.exec(), spec).await
    }

    async fn index_status(&self) -> Result<IndexStatus, StorageError> {
        self.ready().await?;
        reads::index_status(&mut self.exec()).await
    }

    async fn stats(&self) -> Result<StorageStats, StorageError> {
        self.ready().await?;
        reads::stats(&mut self.exec()).await
    }
}

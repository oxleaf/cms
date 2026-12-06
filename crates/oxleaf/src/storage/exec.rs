//! How storage runs SQL (docs/spec/storage.md 2.1, D-FIT-05): runtime-built statements with
//! typed binds (`laravel::db::Value`) on the app's default connection of Laravel Rust, on the
//! storage handle or on the transaction of a `Tx`, read back with `laravel::db::FromRow`.
//!
//! Every statement goes through [`Exec`], the one wrapper of 2.1. Inside `Tx::scope` a `Tx` runs
//! its statements on the default connection, which then joins the transaction (5.1). It counts the
//! statement for `Storage::statements_executed` (13.2), truncates a bound time to whole
//! milliseconds (2.2 rule 2), sends a read on the connection to the write connection (5.5 rule 3,
//! D-FIT-08), runs a write that returns rows through the framework's returning methods, and maps
//! database errors to `StorageError` (`Busy` for a lock timeout, a deadlock or a serialization
//! failure; `Database` for the rest, 5.5 rule 9). Placeholders are `$1`, `$2`, … on both databases; the forms that
//! differ per database are those of [`Backend`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use laravel::db::sqlx::{self, AssertSqlSafe};
use laravel::db::{
    AnyConnection, AnyQuery, AnyRow, AnyTransaction, Builder, Decode, FromRow, Value,
};

use super::index_state::CurrentScopes;
use super::plan::{IndexPlan, layout_fingerprint};
use super::{Backend, StorageError, time};
use crate::auth::Roles;
use crate::clock::Clock;
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;

/// The app's default connection, as storage holds it.
pub(crate) type Connection = AnyConnection;
/// The framework's transaction handle of a `Tx` (FA-1).
pub(crate) type Transaction = AnyTransaction<'static>;

/// What a storage handle and its transactions share.
pub(crate) struct Shared {
    pub(crate) backend: Backend,
    pub(crate) schema: Arc<SchemaDescription>,
    pub(crate) sites: Arc<SiteRegistry>,
    pub(crate) clock: Arc<dyn Clock>,
    /// The roles the app registered (docs/spec/editorial-access.md 12.1). Not storage's own: the
    /// auth module checks role handles against them when it writes users inside a `Tx`
    /// (`oxleaf::auth::provision`), which needs no app context. Empty for a handle that
    /// `oxleaf::storage::open` built.
    pub(crate) roles: Arc<Roles>,
    /// The index plan of the schema description, built once at boot (8.4).
    pub(crate) plan: IndexPlan,
    /// The site layout fingerprint of the registry (8.6).
    pub(crate) layout: String,
    /// The content types this process found current (8.6).
    pub(crate) current_scopes: CurrentScopes,
    /// The statements the handle and its transactions have executed since boot.
    statements: AtomicU64,
}

impl Shared {
    pub(crate) fn new(
        backend: Backend,
        schema: Arc<SchemaDescription>,
        sites: Arc<SiteRegistry>,
        clock: Arc<dyn Clock>,
        roles: Arc<Roles>,
    ) -> Shared {
        let plan = IndexPlan::from_schema(&schema);
        let layout = layout_fingerprint(&sites);
        Shared {
            backend,
            schema,
            sites,
            clock,
            roles,
            plan,
            layout,
            current_scopes: CurrentScopes::default(),
            statements: AtomicU64::new(0),
        }
    }

    /// The number of statements counted so far.
    pub(crate) fn statements(&self) -> u64 {
        self.statements.load(Ordering::Relaxed)
    }

    fn count(&self) {
        self.statements.fetch_add(1, Ordering::Relaxed);
    }
}

/// Runs statements on the storage handle or on the transaction of a `Tx`.
pub(crate) struct Exec<'a> {
    target: Target<'a>,
    shared: &'a Shared,
    /// Whether its statements count for `Storage::statements_executed` (13.2).
    counted: bool,
}

enum Target<'a> {
    Connection(&'a AnyConnection),
    Transaction(&'a mut AnyTransaction<'static>),
    /// A `Tx` whose transaction ended without `commit` or `rollback`: its `scope` was dropped
    /// before it finished, which rolled the transaction back. Every statement fails, so none runs
    /// outside the transaction.
    Ended,
}

impl<'a> Exec<'a> {
    /// Statements on the handle's connection, each a single, self-contained statement (5.6).
    pub(crate) fn connection(connection: &'a AnyConnection, shared: &'a Shared) -> Exec<'a> {
        Exec {
            target: Target::Connection(connection),
            shared,
            counted: true,
        }
    }

    /// Statements inside the transaction of a `Tx`.
    pub(crate) fn transaction(
        transaction: &'a mut AnyTransaction<'static>,
        shared: &'a Shared,
    ) -> Exec<'a> {
        Exec {
            target: Target::Transaction(transaction),
            shared,
            counted: true,
        }
    }

    /// Statements of another module on the default connection, not counted: `Tx::framework`
    /// while the `Tx`'s scope runs, where the connection joins its transaction.
    pub(crate) fn uncounted_connection(
        connection: &'a AnyConnection,
        shared: &'a Shared,
    ) -> Exec<'a> {
        Exec {
            target: Target::Connection(connection),
            shared,
            counted: false,
        }
    }

    /// Statements of a `Tx` whose transaction ended: each fails with `StorageError::Database`.
    pub(crate) fn ended(shared: &'a Shared, counted: bool) -> Exec<'a> {
        Exec {
            target: Target::Ended,
            shared,
            counted,
        }
    }

    /// Statements of another module inside the transaction of a `Tx`, not counted
    /// (`Tx::framework`).
    pub(crate) fn uncounted_transaction(
        transaction: &'a mut AnyTransaction<'static>,
        shared: &'a Shared,
    ) -> Exec<'a> {
        Exec {
            target: Target::Transaction(transaction),
            shared,
            counted: false,
        }
    }

    /// The same connection or transaction for storage's own bookkeeping, whose statements are
    /// not counted: the reads of `oxleaf_index_state` that decide whether a query may use an
    /// index key (8.6), and the once-per-process version check. A refused query then reports
    /// `IndexStale` without a counted statement (10.8), and the first indexed query after boot
    /// keeps its budget (13.2).
    pub(crate) fn uncounted(&mut self) -> Exec<'_> {
        let target = match &mut self.target {
            Target::Connection(connection) => Target::Connection(connection),
            Target::Transaction(transaction) => Target::Transaction(transaction),
            Target::Ended => Target::Ended,
        };
        Exec {
            target,
            shared: self.shared,
            counted: false,
        }
    }

    /// What the handle and its transactions share: the backend, the schema description, the
    /// sites and the clock.
    pub(crate) fn shared(&self) -> &'a Shared {
        self.shared
    }

    pub(crate) fn backend(&self) -> Backend {
        self.shared.backend
    }

    /// Runs `work` once what these statements wrote and read is committed: right away on storage's
    /// connection when its task has no transaction open, else as after-commit work of the
    /// outermost transaction, which a rollback discards (5.5 rule 10). On the connection the
    /// framework finds the transaction its task runs in (`db::after_commit`), the scope of a `Tx`
    /// included; a `Tx` outside its scope registers on its own transaction.
    ///
    /// # Errors
    ///
    /// `Database` when the transaction has already rolled back.
    pub(crate) async fn after_commit<F, Fut>(&mut self, work: F) -> Result<(), StorageError>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        let registered = match &mut self.target {
            Target::Connection(_) => laravel::db::after_commit(work).await,
            Target::Transaction(transaction) => transaction.after_commit(work).await,
            Target::Ended => return Err(ended()),
        };
        registered.map_err(database_error)
    }

    /// The statement with its binds, counted. A read on the connection asks for the write
    /// connection, so it never reads from a replica that lags behind (5.5 rule 3); a statement
    /// in a transaction runs on the writer anyway.
    fn query(&mut self, sql: &str, binds: Vec<Value<'_>>) -> Result<AnyQuery<'_>, StorageError> {
        let mut query = match &mut self.target {
            Target::Connection(connection) => connection
                .query(AssertSqlSafe(sql.to_owned()))
                .use_write_connection(),
            Target::Transaction(transaction) => transaction.query(AssertSqlSafe(sql.to_owned())),
            Target::Ended => return Err(ended()),
        };
        if self.counted {
            self.shared.count();
        }
        for bind in binds {
            query = query.bind(milliseconds(bind));
        }
        Ok(query)
    }

    /// Runs a statement and returns the number of rows it changed.
    pub(crate) async fn execute(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> Result<u64, StorageError> {
        self.query(sql, binds)?
            .statement()
            .await
            .map(|result| result.rows_affected())
            .map_err(database_error)
    }

    /// Runs a read and returns its rows.
    pub(crate) async fn fetch_all<T: FromRow>(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> Result<Vec<T>, StorageError> {
        self.query(sql, binds)?
            .select_as()
            .await
            .map_err(database_error)
    }

    /// Runs a read and returns its first row, if any.
    pub(crate) async fn fetch_optional<T: FromRow>(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> Result<Option<T>, StorageError> {
        self.query(sql, binds)?
            .select_one_as()
            .await
            .map_err(database_error)
    }

    /// Runs an `INSERT … RETURNING` (an upsert too) and returns the rows it returned.
    pub(crate) async fn insert_returning<T: FromRow>(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> Result<Vec<T>, StorageError> {
        self.query(sql, binds)?
            .insert_returning_all_as()
            .await
            .map_err(database_error)
    }

    /// Runs an `UPDATE … RETURNING` and returns the rows it returned.
    pub(crate) async fn update_returning<T: FromRow>(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> Result<Vec<T>, StorageError> {
        self.query(sql, binds)?
            .update_returning_all_as()
            .await
            .map_err(database_error)
    }

    /// A query-builder chain on `table` for the audit log and the auth tables (D-FIT-05), on the
    /// default connection with the write connection for reads (5.5 rule 3). Inside `Tx::scope`
    /// the connection joins the `Tx`'s transaction; through the `Reader` it reads committed
    /// state. The builder takes the connection handle, not `db::table`, because a `Tx` also runs
    /// outside an app context (provisioning, the test kit), where `db::table` cannot resolve the
    /// default connection. Not counted (13.2): these statements are not storage's own.
    ///
    /// # Errors
    ///
    /// `Database` for a `Tx` outside its scope, whose statements run on its transaction handle,
    /// which no builder chain can use, and for a `Tx` that has ended.
    pub(crate) fn table(&self, table: &str) -> Result<Builder, StorageError> {
        match &self.target {
            Target::Connection(connection) => Ok(connection.table(table).use_write_connection()),
            Target::Transaction(_) => Err(StorageError::Database {
                message: format!(
                    "a query on {table} ran outside the scope of its transaction (Tx::scope)"
                ),
            }),
            Target::Ended => Err(ended()),
        }
    }
}

/// A bound value as storage binds it: a time truncated to whole milliseconds (2.2 rule 2).
fn milliseconds(value: Value<'_>) -> Value<'_> {
    match value {
        Value::Timestamp(Some(at)) => Value::Timestamp(Some(time::truncate(at))),
        other => other,
    }
}

/// A `json` column, decoded by the framework and given the number forms of 2.5, so it reads back
/// the same from both databases (D-STORE-13): Postgres keeps `jsonb` numbers as decimals and
/// writes them without an exponent, SQLite keeps the canonical text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StoredJson(pub(crate) serde_json::Value);

impl Decode for StoredJson {
    fn decode(row: &AnyRow, index: usize) -> laravel::Result<Self> {
        let mut value = serde_json::Value::decode(row, index)?;
        super::document::normalize_numbers(&mut value);
        Ok(StoredJson(value))
    }
}

/// Commits the framework transaction, or releases its savepoint. After-commit work that fails does
/// not undo a root commit: the framework then returns an `AfterCommitError` although the data is
/// committed (`laravel-rust-core-0.2.0/src/db/callbacks.rs:306-327`), so the error is reported and
/// the commit succeeds (5.5 rule 10; actions.md 3.4 step 10).
pub(crate) async fn commit(transaction: Transaction) -> Result<(), StorageError> {
    match transaction.commit().await {
        Ok(()) => Ok(()),
        Err(error) if error.is::<laravel::db::AfterCommitError>() => {
            laravel::report(error);
            Ok(())
        }
        Err(error) => Err(database_error(error)),
    }
}

/// The error of every statement of a `Tx` whose scope was dropped before it finished.
pub(crate) fn ended() -> StorageError {
    StorageError::Database {
        message: "the transaction ended when its scope was dropped".to_owned(),
    }
}

/// Rolls the framework transaction back.
pub(crate) async fn rollback(transaction: Transaction) -> Result<(), StorageError> {
    transaction.rollback().await.map_err(database_error)
}

/// `Busy` for a lock timeout, a deadlock or a serialization failure; `Database` otherwise
/// (5.5 rule 9). Storage never retries.
pub(crate) fn database_error(error: laravel::Error) -> StorageError {
    let busy = error
        .downcast_ref::<sqlx::Error>()
        .and_then(sqlx::Error::as_database_error)
        .is_some_and(is_busy);
    if busy {
        return StorageError::Busy;
    }
    StorageError::Database {
        message: format!("{error:#}"),
    }
}

/// Whether the database reported a lock that was not obtained in time, a deadlock or a
/// serialization failure: the Postgres SQLSTATEs `40001`, `40P01` and `55P03`, and every SQLite
/// result code whose primary code is `SQLITE_BUSY` (5) or `SQLITE_LOCKED` (6), read as the
/// framework's own check reads them, which is not public (docs/spec/architecture.md section 10).
fn is_busy(error: &dyn sqlx::error::DatabaseError) -> bool {
    #[cfg(feature = "postgres")]
    if let Some(error) = error.try_downcast_ref::<sqlx::postgres::PgDatabaseError>() {
        return matches!(error.code(), "40001" | "40P01" | "55P03");
    }
    #[cfg(feature = "sqlite")]
    if let Some(error) = error.try_downcast_ref::<sqlx::sqlite::SqliteError>() {
        return sqlx::error::DatabaseError::code(error)
            .and_then(|code| code.parse::<u32>().ok())
            .is_some_and(|code| matches!(code & 0xff, 5 | 6));
    }
    false
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use laravel::db::{FromRow, Value};
    use laravel::time::Timestamp;
    use serde_json::json;

    use super::StoredJson;
    use crate::id::LeafId;
    use crate::storage::{Backend, StorageError};
    use crate::testing::TestApp;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    #[derive(Debug, FromRow)]
    struct Read {
        id: LeafId,
        parent_id: Option<LeafId>,
        created_at: Timestamp,
        body: StoredJson,
        revision: Option<i64>,
        bytes: i64,
    }

    /// The statements of the storage slice stand on this (FA-2, verified): runtime SQL with
    /// typed binds, affected-row counts, `RETURNING` rows through the framework's returning
    /// methods, and every logical type read back the same on both databases, counted once per
    /// statement (13.2).
    #[laravel::test]
    async fn statements_bind_count_and_read_back_every_logical_type() {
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
        let backend = storage.backend();
        let mut tx = storage.begin().await.expect("a transaction");
        let mut exec = tx.exec();

        let versions: Vec<i64> = exec
            .insert_returning(
                "INSERT INTO oxleaf_trees (site_group, tree_version) VALUES ($1, $2) \
                 RETURNING tree_version",
                vec!["main".into(), 1_i64.into()],
            )
            .await
            .expect("inserted");
        assert_eq!(versions, [1]);
        let sql = "UPDATE oxleaf_trees SET tree_version = tree_version + 1 WHERE site_group = $1";
        assert_eq!(exec.execute(sql, vec!["main".into()]).await, Ok(1));
        assert_eq!(exec.execute(sql, vec!["other".into()]).await, Ok(0));
        let bumped: Vec<i64> = exec
            .update_returning(
                "UPDATE oxleaf_trees SET tree_version = tree_version + 1 WHERE site_group = $1 \
                 RETURNING tree_version",
                vec!["main".into()],
            )
            .await
            .expect("updated");
        assert_eq!(bumped, [3]);

        let leaf = LeafId::new();
        let created = at("2026-12-01T12:00:00.123456Z");
        exec.execute(
            "INSERT INTO oxleaf_leaves (id, site_group, area, content_type, parent_id, position, \
             lineage, depth, trashed_in, created_at, updated_at) \
             VALUES ($1, $2, 'site', 'page', $3, 0, $4, 1, $5, $6, $7)",
            vec![
                leaf.into(),
                "main".into(),
                None::<LeafId>.into(),
                format!("{leaf}/").into(),
                Value::Uuid(None),
                created.into(),
                Value::Timestamp(Some(created)),
            ],
        )
        .await
        .expect("a leaf");
        let body = r#"{"fields":{"b":1,"a":"é","n":1e21},"format":1,"slug":""}"#;
        let insert = format!(
            "INSERT INTO oxleaf_documents (leaf_id, site, variant, body, hash, bytes, written_at, \
             revision) VALUES ($1, 'main-en', 'draft', {}, 'h', $2, $4, $5)",
            backend.json_param(3),
        );
        exec.execute(
            &insert,
            vec![
                leaf.into(),
                46_i64.into(),
                body.into(),
                at("2026-12-01T12:00:05Z").into(),
                Value::BigInteger(None),
            ],
        )
        .await
        .expect("a document");

        let read: Read = exec
            .fetch_optional(
                "SELECT l.id, l.parent_id, l.created_at, d.body, d.revision, d.bytes \
                 FROM oxleaf_leaves l JOIN oxleaf_documents d ON d.leaf_id = l.id \
                 WHERE l.id = $1",
                vec![leaf.into()],
            )
            .await
            .expect("read")
            .expect("one row");
        assert_eq!(read.id, leaf);
        assert_eq!(read.parent_id, None);
        // Truncated to whole milliseconds before it was bound (2.2 rule 2).
        assert_eq!(read.created_at, at("2026-12-01T12:00:00.123Z"));
        assert_eq!(
            read.body,
            StoredJson(
                json!({ "fields": { "a": "é", "b": 1, "n": 1e21 }, "format": 1, "slug": "" })
            )
        );
        assert_eq!(read.revision, None);
        assert_eq!(read.bytes, 46);

        // A time equals its bound value at millisecond precision.
        let found: Option<LeafId> = exec
            .fetch_optional(
                "SELECT id FROM oxleaf_leaves WHERE created_at = $1",
                vec![at("2026-12-01T12:00:00.123999Z").into()],
            )
            .await
            .expect("read");
        assert_eq!(found, Some(leaf));

        exec.execute(
            "INSERT INTO oxleaf_index_bool (leaf_id, site, variant, field, ord, content_type, value) \
             VALUES ($1, 'main-en', 'draft', 'flag', 0, 'page', $2)",
            vec![leaf.into(), true.into()],
        )
        .await
        .expect("a bool");
        let value: Option<bool> = exec
            .fetch_optional(
                "SELECT value FROM oxleaf_index_bool WHERE leaf_id = $1 AND value = $2",
                vec![leaf.into(), true.into()],
            )
            .await
            .expect("read");
        assert_eq!(value, Some(true));
        assert!(matches!(
            exec.fetch_optional::<(LeafId, String)>(
                "SELECT leaf_id, missing FROM oxleaf_index_bool",
                vec![]
            )
            .await,
            Err(StorageError::Database { .. })
        ));
        tx.rollback().await.expect("rolled back");

        // Eleven statements; `BEGIN`, the SQLite write lock and `ROLLBACK` are not counted.
        assert_eq!(storage.statements_executed(), 11);
        assert_eq!(app.database().count("oxleaf_leaves").await, 0);
        assert!(matches!(backend, Backend::Postgres | Backend::Sqlite));
    }

    /// The nil UUID never enters Oxleaf from a row (2.3).
    #[laravel::test]
    async fn a_nil_identifier_in_a_row_is_a_database_error() {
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
        let mut tx = storage.begin().await.expect("a transaction");
        let mut exec = tx.exec();

        let read = exec
            .fetch_optional::<LeafId>("SELECT $1 AS id", vec![uuid::Uuid::nil().into()])
            .await;

        assert!(
            matches!(read, Err(StorageError::Database { .. })),
            "{read:?}"
        );
        tx.rollback().await.expect("rolled back");
    }
}

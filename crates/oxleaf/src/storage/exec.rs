//! How storage runs SQL: runtime-built statements with typed binds (`laravel::db::Value`) on the
//! app's default connection of Laravel Rust, on the storage handle or on the transaction of a `Tx`,
//! read back with `laravel::db::FromRow`.
//!
//! Every statement goes through [`Exec`], the one wrapper. Inside `Tx::scope` a `Tx` runs its
//! statements on the default connection, which then joins the transaction. It counts the statement
//! for `Storage::statements_executed`, truncates a bound time to whole milliseconds, sends a read
//! on the connection to the write connection, runs a write that returns rows through the
//! framework's returning methods, and maps database errors to `StorageError` (`Busy` for a lock
//! timeout, a deadlock or a serialization failure; `Database` for the rest). Placeholders are `$1`,
//! `$2`, … on both databases; on SQLite the wrapper sends them as `?1`, `?2`, … (see
//! [`numbered_placeholders`]). The forms that differ per database are those of [`Backend`].

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use laravel::db::{
    AssertSqlSafe, Builder, Connection, DatabaseError, Decode, ErrorKind, FromRow, Query, Row,
    Transaction, Value,
};

use super::index_state::CurrentScopes;
use super::plan::{IndexPlan, layout_fingerprint};
use super::{Backend, StorageError, time};
use crate::auth::Roles;
use crate::clock::Clock;
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;

/// What a storage handle and its transactions share.
pub(crate) struct Shared {
    pub(crate) backend: Backend,
    pub(crate) schema: Arc<SchemaDescription>,
    pub(crate) sites: Arc<SiteRegistry>,
    pub(crate) clock: Arc<dyn Clock>,
    /// The roles the app registered. Not storage's own: the auth module checks role handles against
    /// them when it writes users inside a `Tx` (`oxleaf::auth::provision`), which needs no app
    /// context. Empty for a handle that `oxleaf::storage::open` built.
    pub(crate) roles: Arc<Roles>,
    /// The index plan of the schema description, built once at boot.
    pub(crate) plan: IndexPlan,
    /// The site layout fingerprint of the registry.
    pub(crate) layout: String,
    /// The content types this process found current.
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
    /// Whether its statements count for `Storage::statements_executed`.
    counted: bool,
}

enum Target<'a> {
    Connection(&'a Connection),
    Transaction(&'a mut Transaction<'static>),
    /// A `Tx` whose transaction ended without `commit` or `rollback`: its `scope` was dropped
    /// before it finished, which rolled the transaction back. Every statement fails, so none runs
    /// outside the transaction.
    Ended,
}

impl<'a> Exec<'a> {
    /// Statements on the handle's connection, each a single, self-contained statement.
    pub(crate) fn connection(connection: &'a Connection, shared: &'a Shared) -> Exec<'a> {
        Exec {
            target: Target::Connection(connection),
            shared,
            counted: true,
        }
    }

    /// Statements inside the transaction of a `Tx`.
    pub(crate) fn transaction(
        transaction: &'a mut Transaction<'static>,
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
    pub(crate) fn uncounted_connection(connection: &'a Connection, shared: &'a Shared) -> Exec<'a> {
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
        transaction: &'a mut Transaction<'static>,
        shared: &'a Shared,
    ) -> Exec<'a> {
        Exec {
            target: Target::Transaction(transaction),
            shared,
            counted: false,
        }
    }

    /// The same connection or transaction for storage's own bookkeeping, whose statements are not
    /// counted: the reads of `oxleaf_index_state` that decide whether a query may use an index key,
    /// and the once-per-process version check. A refused query then reports `IndexStale` without a
    /// counted statement, and the first indexed query after boot keeps its budget.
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
    /// connection when its task has no transaction open, else as after-commit work of the outermost
    /// transaction, which a rollback discards. On the connection the framework finds the
    /// transaction its task runs in (`db::after_commit`), the scope of a `Tx` included; a `Tx`
    /// outside its scope registers on its own transaction.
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
    /// connection, so it never reads from a replica that lags behind; a statement in a transaction
    /// runs on the writer anyway.
    fn query(&mut self, sql: &str, binds: Vec<Value<'_>>) -> Result<Query<'_>, StorageError> {
        let sql = match self.shared.backend {
            Backend::Postgres => sql.to_owned(),
            Backend::Sqlite => numbered_placeholders(sql).into_owned(),
        };
        let mut query = match &mut self.target {
            Target::Connection(connection) => {
                connection.query(AssertSqlSafe(sql)).use_write_connection()
            }
            Target::Transaction(transaction) => transaction.query(AssertSqlSafe(sql)),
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

    /// A query-builder chain on `table` for the audit log and the auth tables, on the default
    /// connection with the write connection for reads. Inside `Tx::scope` the connection joins the
    /// `Tx`'s transaction; through the `Reader` it reads committed state. The builder takes the
    /// connection handle, not `db::table`, because a `Tx` also runs outside an app context
    /// (provisioning, the test kit), where `db::table` cannot resolve the default connection. Not
    /// counted: these statements are not storage's own.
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

/// A bound value as storage binds it: a time truncated to whole milliseconds.
fn milliseconds(value: Value<'_>) -> Value<'_> {
    match value {
        Value::Timestamp(Some(at)) => Value::Timestamp(Some(time::truncate(at))),
        other => other,
    }
}

/// A `json` column, decoded by the framework and given the canonical number forms, so it reads back
/// the same from both databases: Postgres keeps `jsonb` numbers as decimals and writes them without
/// an exponent, SQLite keeps the canonical text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StoredJson(pub(crate) serde_json::Value);

impl Decode for StoredJson {
    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        let mut value = serde_json::Value::decode(row, index)?;
        super::document::normalize_numbers(&mut value);
        Ok(StoredJson(value))
    }
}

/// Commits the framework transaction, or releases its savepoint. After-commit work that fails does
/// not undo a root commit: the framework then returns an `AfterCommitError` although the data is
/// committed (`laravel-rust-database-0.3.0/src/db/transaction.rs:268-276`), so the error is
/// reported and the commit succeeds.
pub(crate) async fn commit(transaction: Transaction<'static>) -> Result<(), StorageError> {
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
pub(crate) async fn rollback(transaction: Transaction<'static>) -> Result<(), StorageError> {
    transaction.rollback().await.map_err(database_error)
}

/// `Busy` for a lock timeout, a deadlock or a serialization failure; `Database` otherwise. Storage
/// never retries.
pub(crate) fn database_error(error: laravel::Error) -> StorageError {
    let busy = error
        .downcast_ref::<DatabaseError>()
        .and_then(DatabaseError::as_server_error)
        .is_some_and(|server| {
            matches!(
                server.kind,
                ErrorKind::Deadlock
                    | ErrorKind::SerializationFailure
                    | ErrorKind::Busy
                    | ErrorKind::Locked
            ) || server.code.as_deref() == Some(LOCK_NOT_AVAILABLE)
        });
    if busy {
        return StorageError::Busy;
    }
    StorageError::Database {
        message: format!("{error:#}"),
    }
}

/// The Postgres SQLSTATE of a lock wait that `lock_timeout` ended. The framework classifies the
/// deadlock (`40P01`), the serialization failure (`40001`) and SQLite's `SQLITE_BUSY` and
/// `SQLITE_LOCKED` with every extended code, but this one as `Other`
/// (`laravel-rust-database-0.3.0/src/db/driver/error.rs:233-275`).
const LOCK_NOT_AVAILABLE: &str = "55P03";

/// `sql` with every `$n` outside quoted text and comments written `?n`. The framework's SQLite
/// driver binds the values by position, and SQLite numbers a `$n` parameter by its first appearance
/// in the text, so `VALUES ($2, $1)` would take the first value for `$2`; a `?n` parameter keeps
/// its own number (`laravel-rust-database-0.3.0/src/db/driver/sqlite.rs:521-551, 636-645`).
pub(crate) fn numbered_placeholders(sql: &str) -> Cow<'_, str> {
    if !sql.contains('$') {
        return Cow::Borrowed(sql);
    }
    let mut bytes = sql.as_bytes().to_vec();
    let mut at = 0;
    while at < bytes.len() {
        at = match bytes[at] {
            quote @ (b'\'' | b'"' | b'`') => {
                let close = bytes[at + 1..].iter().position(|&byte| byte == quote);
                close.map_or(bytes.len(), |close| at + close + 2)
            }
            b'-' if bytes.get(at + 1) == Some(&b'-') => {
                let end = bytes[at..].iter().position(|&byte| byte == b'\n');
                end.map_or(bytes.len(), |end| at + end + 1)
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let end = bytes[at + 2..].windows(2).position(|pair| pair == b"*/");
                end.map_or(bytes.len(), |end| at + end + 4)
            }
            b'$' if bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
                && !at
                    .checked_sub(1)
                    .is_some_and(|before| is_identifier_byte(bytes[before])) =>
            {
                bytes[at] = b'?';
                at + 1
            }
            _ => at + 1,
        };
    }
    // Only an ASCII `$` became an ASCII `?`, so the text is still UTF-8.
    Cow::Owned(String::from_utf8(bytes).expect("UTF-8 text with ASCII replacements"))
}

/// A byte that continues an unquoted SQLite identifier, in which a `$` is part of the name.
const fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

/// Where a statement of the test kit runs (`oxleaf::testing`): a connection of the kit's own
/// `DatabaseManager`, or a transaction on it. The kit's statements go through this entry, so only
/// this file calls the read methods of a framework query: it rewrites the placeholders on SQLite
/// as [`Exec`] does, asks for the write connection and counts nothing.
#[cfg(feature = "testing")]
pub(crate) enum KitStatement<'a, 'c> {
    Connection(&'a Connection),
    Transaction(&'a mut Transaction<'c>),
}

#[cfg(feature = "testing")]
impl KitStatement<'_, '_> {
    fn query(&mut self, sql: &str, binds: Vec<Value<'_>>) -> Query<'_> {
        let mut query = match self {
            KitStatement::Connection(connection) => {
                let sql = kit_sql(connection.driver(), sql);
                connection.query(AssertSqlSafe(sql)).use_write_connection()
            }
            KitStatement::Transaction(transaction) => {
                let sql = kit_sql(transaction.driver(), sql);
                transaction.query(AssertSqlSafe(sql))
            }
        };
        for bind in binds {
            query = query.bind(bind);
        }
        query
    }

    /// Runs a read and returns its rows.
    pub(crate) async fn rows(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> laravel::Result<Vec<Row>> {
        self.query(sql, binds).select().await
    }

    /// Runs one statement and returns the number of rows it changed.
    pub(crate) async fn execute(
        &mut self,
        sql: &str,
        binds: Vec<Value<'_>>,
    ) -> laravel::Result<u64> {
        let result = self.query(sql, binds).statement().await?;
        Ok(result.rows_affected())
    }

    /// Runs SQL without preparing it and without binds: statements that cannot be prepared
    /// (`CREATE DATABASE`), or several separated by semicolons.
    pub(crate) async fn unprepared(&mut self, sql: &str) -> laravel::Result<()> {
        self.query(sql, Vec::new()).unprepared().await.map(drop)
    }
}

#[cfg(feature = "testing")]
fn kit_sql(driver: laravel::db::Driver, sql: &str) -> String {
    match driver {
        laravel::db::Driver::Sqlite => numbered_placeholders(sql).into_owned(),
        _ => sql.to_owned(),
    }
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

    /// Storage's statements stand on this: runtime SQL with typed binds, affected-row counts,
    /// `RETURNING` rows through the framework's returning methods, and every logical type read back
    /// the same on both databases, counted once per statement.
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
        // Truncated to whole milliseconds before it was bound.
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

    #[test]
    fn a_placeholder_keeps_its_number_on_sqlite_outside_quoted_text_and_comments() {
        use super::numbered_placeholders;

        assert_eq!(numbered_placeholders("SELECT 1"), "SELECT 1");
        assert_eq!(
            numbered_placeholders("VALUES ($3, $1, $12)"),
            "VALUES (?3, ?1, ?12)"
        );
        assert_eq!(
            numbered_placeholders(
                "SELECT '$1', \"a$1\", `$2` -- $3\n, $4 /* $5 */ FROM t$1 WHERE x = $6"
            ),
            "SELECT '$1', \"a$1\", `$2` -- $3\n, ?4 /* $5 */ FROM t$1 WHERE x = ?6"
        );
        assert_eq!(
            numbered_placeholders("body = '$.a' AND 'it''s $2' = $2 AND $ = 'é$1' AND $1"),
            "body = '$.a' AND 'it''s $2' = ?2 AND $ = 'é$1' AND ?1"
        );
        assert_eq!(numbered_placeholders("x = '$1"), "x = '$1");
    }

    /// The nil UUID never enters Oxleaf from a row.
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

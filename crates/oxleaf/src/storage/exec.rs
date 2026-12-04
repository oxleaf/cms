//! How storage runs SQL (docs/spec/storage.md 2.1, D4 of the slice plan): runtime-built
//! statements with bound parameters on the app's default connection of Laravel Rust, through the
//! framework's raw queries (FA-2), on the storage handle or on the transaction of a `Tx`.
//!
//! Every statement goes through [`Exec`], which counts it for `Storage::statements_executed`
//! (13.2) and maps database errors to `StorageError` (`Busy` for a lock timeout, a deadlock or a
//! serialization failure; `Database` for the rest, 5.5 rule 9). Placeholders are `$1`, `$2`, …
//! on both databases; the forms that differ per database are those of [`Backend`].
//!
//! Without a database feature (`postgres`, `sqlite`) the same API exists over uninhabited types,
//! so the shared storage code compiles and nothing can run.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};

use super::Backend;
use super::index_state::CurrentScopes;
use super::plan::{IndexPlan, layout_fingerprint};
use crate::auth::Roles;
use crate::clock::Clock;
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;

/// What a storage handle and its transactions share.
pub(crate) struct Shared {
    #[cfg_attr(
        not(any(feature = "postgres", feature = "sqlite")),
        allow(dead_code, reason = "nothing runs without a database feature")
    )]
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
    #[allow(dead_code, reason = "used only with a database feature")]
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
    #[cfg_attr(
        not(any(feature = "postgres", feature = "sqlite")),
        allow(dead_code, reason = "nothing runs without a database feature")
    )]
    pub(crate) fn statements(&self) -> u64 {
        self.statements.load(Ordering::Relaxed)
    }

    #[allow(dead_code, reason = "used only with a database feature")]
    fn count(&self) {
        self.statements.fetch_add(1, Ordering::Relaxed);
    }
}

/// A bound parameter, typed so that a `NULL` has the column's type on Postgres.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    dead_code,
    reason = "the primitives and reads of the storage slice use it"
)]
pub(crate) enum Bind {
    Text(Option<String>),
    Int(Option<i64>),
    Float(Option<f64>),
    Bool(Option<bool>),
    Uuid(Option<uuid::Uuid>),
    /// A time, bound as its fixed-width text (2.2 rule 2); place it with `Backend::time_param`.
    Time(Option<DateTime<Utc>>),
    /// Canonical JSON text; place it with `Backend::json_param`.
    Json(Option<String>),
}

impl From<&str> for Bind {
    fn from(text: &str) -> Bind {
        Bind::Text(Some(text.to_owned()))
    }
}

impl From<String> for Bind {
    fn from(text: String) -> Bind {
        Bind::Text(Some(text))
    }
}

impl From<i64> for Bind {
    fn from(value: i64) -> Bind {
        Bind::Int(Some(value))
    }
}

impl From<bool> for Bind {
    fn from(value: bool) -> Bind {
        Bind::Bool(Some(value))
    }
}

impl From<Option<String>> for Bind {
    fn from(text: Option<String>) -> Bind {
        Bind::Text(text)
    }
}

impl From<Option<&str>> for Bind {
    fn from(text: Option<&str>) -> Bind {
        Bind::Text(text.map(str::to_owned))
    }
}

impl From<u32> for Bind {
    fn from(value: u32) -> Bind {
        Bind::Int(Some(i64::from(value)))
    }
}

impl From<Option<u32>> for Bind {
    fn from(value: Option<u32>) -> Bind {
        Bind::Int(value.map(i64::from))
    }
}

impl From<uuid::Uuid> for Bind {
    fn from(id: uuid::Uuid) -> Bind {
        Bind::Uuid(Some(id))
    }
}

impl From<Option<uuid::Uuid>> for Bind {
    fn from(id: Option<uuid::Uuid>) -> Bind {
        Bind::Uuid(id)
    }
}

impl From<crate::id::LeafId> for Bind {
    fn from(id: crate::id::LeafId) -> Bind {
        Bind::Uuid(Some(id.as_uuid()))
    }
}

impl From<Option<crate::id::LeafId>> for Bind {
    fn from(id: Option<crate::id::LeafId>) -> Bind {
        Bind::Uuid(id.map(|id| id.as_uuid()))
    }
}

impl From<crate::id::RevisionId> for Bind {
    fn from(id: crate::id::RevisionId) -> Bind {
        Bind::Uuid(Some(id.as_uuid()))
    }
}

impl From<crate::id::AssetId> for Bind {
    fn from(id: crate::id::AssetId) -> Bind {
        Bind::Uuid(Some(id.as_uuid()))
    }
}

impl From<f64> for Bind {
    fn from(value: f64) -> Bind {
        Bind::Float(Some(value))
    }
}

impl From<DateTime<Utc>> for Bind {
    fn from(at: DateTime<Utc>) -> Bind {
        Bind::Time(Some(at))
    }
}

#[cfg(any(feature = "postgres", feature = "sqlite"))]
#[allow(unused_imports, reason = "the reads of the storage slice use `Row`")]
pub(crate) use self::framework::{
    Connection, Exec, Row, Transaction, commit, database_error, rollback,
};
#[cfg(not(any(feature = "postgres", feature = "sqlite")))]
#[allow(unused_imports, reason = "the reads of the storage slice use `Row`")]
pub(crate) use self::none::{Connection, Exec, Row, Transaction, commit, rollback};

#[cfg(any(feature = "postgres", feature = "sqlite"))]
mod framework {
    use std::borrow::Cow;

    use chrono::{DateTime, Utc};
    use laravel::db::sqlx::{self, AssertSqlSafe};
    use laravel::db::{AnyConnection, AnyQuery, AnyRow, AnyTransaction, Value};
    use serde_json::Value as Json;

    use super::{Bind, Shared};
    use crate::storage::{Backend, StorageError, time};

    /// The app's default connection, as storage holds it.
    pub(crate) type Connection = AnyConnection;
    /// The framework's transaction handle of a `Tx` (FA-1).
    pub(crate) type Transaction = AnyTransaction<'static>;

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
    }

    #[allow(
        dead_code,
        reason = "the primitives and reads of the storage slice use them"
    )]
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

        /// The same connection or transaction for storage's own bookkeeping, whose statements
        /// are not counted: the reads of `oxleaf_index_state` that decide whether a query may use
        /// an index key (8.6). A refused query then reports `IndexStale` without a counted
        /// statement (10.8), and the first indexed query after boot keeps its budget (13.2), as
        /// the once-per-process version check does.
        pub(crate) fn uncounted(&mut self) -> Exec<'_> {
            let target = match &mut self.target {
                Target::Connection(connection) => Target::Connection(connection),
                Target::Transaction(transaction) => Target::Transaction(transaction),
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

        fn query(&mut self, sql: &str, binds: Vec<Bind>) -> AnyQuery<'_> {
            if self.counted {
                self.shared.count();
            }
            let mut query = match &mut self.target {
                Target::Connection(connection) => connection.query(AssertSqlSafe(sql.to_owned())),
                Target::Transaction(transaction) => {
                    transaction.query(AssertSqlSafe(sql.to_owned()))
                }
            };
            for bind in binds {
                query = query.bind(value(bind));
            }
            query
        }

        /// Runs a statement and returns the number of rows it changed.
        pub(crate) async fn execute(
            &mut self,
            sql: &str,
            binds: Vec<Bind>,
        ) -> Result<u64, StorageError> {
            self.query(sql, binds)
                .statement()
                .await
                .map(|result| result.rows_affected())
                .map_err(database_error)
        }

        /// Runs a statement and returns its rows (also the `RETURNING` rows of a write).
        pub(crate) async fn fetch_all(
            &mut self,
            sql: &str,
            binds: Vec<Bind>,
        ) -> Result<Vec<Row>, StorageError> {
            self.query(sql, binds)
                .select()
                .await
                .map(|rows| rows.into_iter().map(Row).collect())
                .map_err(database_error)
        }

        /// Runs a statement and returns its first row, if any.
        pub(crate) async fn fetch_optional(
            &mut self,
            sql: &str,
            binds: Vec<Bind>,
        ) -> Result<Option<Row>, StorageError> {
            Ok(self.fetch_all(sql, binds).await?.into_iter().next())
        }
    }

    /// The framework value of a bound parameter.
    fn value(bind: Bind) -> Value<'static> {
        match bind {
            Bind::Text(text) => Value::Text(text.map(Cow::Owned)),
            Bind::Int(value) => Value::BigInteger(value),
            Bind::Float(value) => Value::Double(value),
            Bind::Bool(value) => Value::Boolean(value),
            Bind::Uuid(value) => Value::Uuid(value),
            Bind::Time(at) => Value::Text(at.map(|at| Cow::Owned(time::to_text(at)))),
            Bind::Json(text) => Value::Text(text.map(Cow::Owned)),
        }
    }

    /// One row of a result. A `time` column must be selected with `Backend::time_column` and a
    /// `json` column with `Backend::json_column`.
    pub(crate) struct Row(AnyRow);

    #[allow(
        dead_code,
        reason = "the primitives and reads of the storage slice use them"
    )]
    impl Row {
        fn get<T: laravel::db::Decode>(&self, column: &str) -> Result<T, StorageError> {
            self.0
                .try_get::<T>(column)
                .map_err(|error| StorageError::Database {
                    message: format!("cannot read the column {column}: {error:#}"),
                })
        }

        pub(crate) fn text(&self, column: &str) -> Result<String, StorageError> {
            self.get(column)
        }

        pub(crate) fn opt_text(&self, column: &str) -> Result<Option<String>, StorageError> {
            self.get(column)
        }

        pub(crate) fn int(&self, column: &str) -> Result<i64, StorageError> {
            self.get(column)
        }

        pub(crate) fn opt_int(&self, column: &str) -> Result<Option<i64>, StorageError> {
            self.get(column)
        }

        pub(crate) fn float(&self, column: &str) -> Result<f64, StorageError> {
            self.get(column)
        }

        pub(crate) fn bool(&self, column: &str) -> Result<bool, StorageError> {
            self.get(column)
        }

        pub(crate) fn uuid(&self, column: &str) -> Result<uuid::Uuid, StorageError> {
            self.get(column)
        }

        pub(crate) fn opt_uuid(&self, column: &str) -> Result<Option<uuid::Uuid>, StorageError> {
            self.get(column)
        }

        pub(crate) fn time(&self, column: &str) -> Result<DateTime<Utc>, StorageError> {
            time::from_text(&self.text(column)?)
        }

        pub(crate) fn opt_time(&self, column: &str) -> Result<Option<DateTime<Utc>>, StorageError> {
            self.opt_text(column)?
                .map(|text| time::from_text(&text))
                .transpose()
        }

        /// A `json` column, parsed in Rust (D-STORE-13), its numbers in the form of 2.5, so it
        /// reads back the same from both databases.
        pub(crate) fn json(&self, column: &str) -> Result<Json, StorageError> {
            let text = self.text(column)?;
            let mut value: Json =
                serde_json::from_str(&text).map_err(|error| StorageError::Database {
                    message: format!("the column {column} holds no JSON: {error}"),
                })?;
            crate::storage::document::normalize_numbers(&mut value);
            Ok(value)
        }

        /// A nullable `json` column, parsed in Rust, as [`Row::json`].
        pub(crate) fn opt_json(&self, column: &str) -> Result<Option<Json>, StorageError> {
            if self.opt_text(column)?.is_none() {
                return Ok(None);
            }
            self.json(column).map(Some)
        }
    }

    /// Commits the framework transaction.
    pub(crate) async fn commit(transaction: Transaction) -> Result<(), StorageError> {
        transaction.commit().await.map_err(database_error)
    }

    /// Rolls the framework transaction back.
    pub(crate) async fn rollback(transaction: Transaction) -> Result<(), StorageError> {
        transaction.rollback().await.map_err(database_error)
    }

    /// The database's codes for a lock that was not obtained in time, a deadlock and a
    /// serialization failure: Postgres SQLSTATEs, and SQLite's primary and extended result
    /// codes of `SQLITE_BUSY` and `SQLITE_LOCKED`.
    const BUSY_CODES: [&str; 9] = [
        "40001", "40P01", "55P03", // Postgres
        "5", "261", "517", "773", "6", "262", // SQLite
    ];

    /// `Busy` for a lock timeout, a deadlock or a serialization failure; `Database` otherwise
    /// (5.5 rule 9). Storage never retries.
    pub(crate) fn database_error(error: laravel::Error) -> StorageError {
        let code = error
            .downcast_ref::<sqlx::Error>()
            .and_then(sqlx::Error::as_database_error)
            .and_then(|error| error.code().map(|code| code.into_owned()));
        if code.is_some_and(|code| BUSY_CODES.contains(&code.as_str())) {
            return StorageError::Busy;
        }
        StorageError::Database {
            message: format!("{error:#}"),
        }
    }
}

#[cfg(not(any(feature = "postgres", feature = "sqlite")))]
mod none {
    use std::convert::Infallible;
    use std::marker::PhantomData;

    use chrono::{DateTime, Utc};

    use super::{Bind, Shared};
    use crate::storage::{Backend, StorageError};

    /// No database feature: there is no connection.
    pub(crate) enum Connection {}
    /// No database feature: there is no transaction.
    pub(crate) enum Transaction {}

    pub(crate) struct Exec<'a> {
        never: Infallible,
        _shared: PhantomData<&'a Shared>,
    }

    #[allow(
        dead_code,
        reason = "the primitives and reads of the storage slice use them"
    )]
    impl<'a> Exec<'a> {
        pub(crate) fn connection(connection: &'a Connection, _shared: &'a Shared) -> Exec<'a> {
            match *connection {}
        }

        pub(crate) fn transaction(
            transaction: &'a mut Transaction,
            _shared: &'a Shared,
        ) -> Exec<'a> {
            match *transaction {}
        }

        pub(crate) fn uncounted_transaction(
            transaction: &'a mut Transaction,
            _shared: &'a Shared,
        ) -> Exec<'a> {
            match *transaction {}
        }

        pub(crate) fn shared(&self) -> &'a Shared {
            match self.never {}
        }

        pub(crate) fn uncounted(&mut self) -> Exec<'_> {
            match self.never {}
        }

        pub(crate) fn backend(&self) -> Backend {
            match self.never {}
        }

        pub(crate) async fn execute(
            &mut self,
            _sql: &str,
            _binds: Vec<Bind>,
        ) -> Result<u64, StorageError> {
            match self.never {}
        }

        pub(crate) async fn fetch_all(
            &mut self,
            _sql: &str,
            _binds: Vec<Bind>,
        ) -> Result<Vec<Row>, StorageError> {
            match self.never {}
        }

        pub(crate) async fn fetch_optional(
            &mut self,
            _sql: &str,
            _binds: Vec<Bind>,
        ) -> Result<Option<Row>, StorageError> {
            match self.never {}
        }
    }

    pub(crate) struct Row {
        never: Infallible,
    }

    #[allow(
        dead_code,
        reason = "the primitives and reads of the storage slice use them"
    )]
    impl Row {
        pub(crate) fn text(&self, _column: &str) -> Result<String, StorageError> {
            match self.never {}
        }

        pub(crate) fn opt_text(&self, _column: &str) -> Result<Option<String>, StorageError> {
            match self.never {}
        }

        pub(crate) fn int(&self, _column: &str) -> Result<i64, StorageError> {
            match self.never {}
        }

        pub(crate) fn opt_int(&self, _column: &str) -> Result<Option<i64>, StorageError> {
            match self.never {}
        }

        pub(crate) fn float(&self, _column: &str) -> Result<f64, StorageError> {
            match self.never {}
        }

        pub(crate) fn bool(&self, _column: &str) -> Result<bool, StorageError> {
            match self.never {}
        }

        pub(crate) fn uuid(&self, _column: &str) -> Result<uuid::Uuid, StorageError> {
            match self.never {}
        }

        pub(crate) fn opt_uuid(&self, _column: &str) -> Result<Option<uuid::Uuid>, StorageError> {
            match self.never {}
        }

        pub(crate) fn time(&self, _column: &str) -> Result<DateTime<Utc>, StorageError> {
            match self.never {}
        }

        pub(crate) fn opt_time(
            &self,
            _column: &str,
        ) -> Result<Option<DateTime<Utc>>, StorageError> {
            match self.never {}
        }

        pub(crate) fn json(&self, _column: &str) -> Result<serde_json::Value, StorageError> {
            match self.never {}
        }

        pub(crate) fn opt_json(
            &self,
            _column: &str,
        ) -> Result<Option<serde_json::Value>, StorageError> {
            match self.never {}
        }
    }

    pub(crate) async fn commit(transaction: Transaction) -> Result<(), StorageError> {
        match transaction {}
    }

    pub(crate) async fn rollback(transaction: Transaction) -> Result<(), StorageError> {
        match transaction {}
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use chrono::{DateTime, Utc};
    use serde_json::json;

    use super::Bind;
    use crate::storage::{Backend, StorageError};
    use crate::testing::TestApp;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a time")
            .with_timezone(&Utc)
    }

    /// The statements of the storage slice stand on this: runtime SQL with typed parameters,
    /// affected-row counts, `RETURNING` rows, and every logical type read back the same on both
    /// databases (FA-2), counted once per statement (13.2).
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

        let rows = exec
            .fetch_all(
                "INSERT INTO oxleaf_trees (site_group, tree_version) VALUES ($1, $2) \
                 RETURNING tree_version",
                vec![Bind::from("main"), Bind::from(1_i64)],
            )
            .await
            .expect("inserted");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].int("tree_version"), Ok(1));
        let sql = "UPDATE oxleaf_trees SET tree_version = tree_version + 1 WHERE site_group = $1";
        assert_eq!(exec.execute(sql, vec!["main".into()]).await, Ok(1));
        assert_eq!(exec.execute(sql, vec!["other".into()]).await, Ok(0));

        let leaf = crate::id::LeafId::new();
        let insert = format!(
            "INSERT INTO oxleaf_leaves (id, site_group, area, content_type, parent_id, position, \
             lineage, depth, trashed_in, created_at, updated_at) \
             VALUES ($1, $2, 'site', 'page', $3, 0, $4, 1, $5, {}, {})",
            backend.time_param(6),
            backend.time_param(7)
        );
        let created = at("2026-12-01T12:00:00.123456Z");
        exec.execute(
            &insert,
            vec![
                Bind::from(leaf),
                Bind::from("main"),
                Bind::Uuid(None),
                Bind::from(format!("{leaf}/")),
                Bind::Uuid(None),
                Bind::from(created),
                Bind::Time(Some(created)),
            ],
        )
        .await
        .expect("a leaf");
        let body = r#"{"fields":{"b":1,"a":"é"},"format":1,"slug":""}"#;
        let insert = format!(
            "INSERT INTO oxleaf_documents (leaf_id, site, variant, body, hash, bytes, written_at, \
             revision) VALUES ($1, 'main-en', 'draft', {}, 'h', $2, {}, $5)",
            backend.json_param(3),
            backend.time_param(4)
        );
        exec.execute(
            &insert,
            vec![
                Bind::from(leaf),
                Bind::Int(Some(46)),
                Bind::Json(Some(body.to_owned())),
                Bind::Time(Some(at("2026-12-01T12:00:05Z"))),
                Bind::Int(None),
            ],
        )
        .await
        .expect("a document");

        let select = format!(
            "SELECT l.id, l.parent_id, {}, {}, d.revision, d.bytes FROM oxleaf_leaves l \
             JOIN oxleaf_documents d ON d.leaf_id = l.id WHERE l.id = $1",
            backend.time_column("l.created_at"),
            backend.json_column("d.body")
        );
        let row = exec
            .fetch_optional(&select, vec![Bind::from(leaf)])
            .await
            .expect("read")
            .expect("one row");
        assert_eq!(row.uuid("id"), Ok(leaf.as_uuid()));
        assert_eq!(row.opt_uuid("parent_id"), Ok(None));
        assert_eq!(row.time("created_at"), Ok(at("2026-12-01T12:00:00.123Z")));
        assert_eq!(
            row.json("body"),
            Ok(json!({ "fields": { "a": "é", "b": 1 }, "format": 1, "slug": "" }))
        );
        assert_eq!(row.opt_int("revision"), Ok(None));
        assert_eq!(row.int("bytes"), Ok(46));

        let insert = format!(
            "INSERT INTO oxleaf_index_bool (leaf_id, site, variant, field, ord, content_type, value) \
             VALUES ($1, 'main-en', 'draft', 'flag', 0, 'page', {})",
            backend.bool_literal(true)
        );
        exec.execute(&insert, vec![Bind::from(leaf)])
            .await
            .expect("a bool");
        let row = exec
            .fetch_optional(
                "SELECT value FROM oxleaf_index_bool WHERE leaf_id = $1 AND value = $2",
                vec![Bind::from(leaf), Bind::from(true)],
            )
            .await
            .expect("read")
            .expect("one row");
        assert_eq!(row.bool("value"), Ok(true));
        assert!(matches!(
            row.text("missing"),
            Err(StorageError::Database { .. })
        ));
        tx.rollback().await.expect("rolled back");

        // Eight statements; `BEGIN`, the SQLite write lock and `ROLLBACK` are not counted.
        assert_eq!(storage.statements_executed(), 8);
        assert_eq!(app.database().count("oxleaf_leaves").await, 0);
        assert!(matches!(backend, Backend::Postgres | Backend::Sqlite));
    }
}

//! The fixture snapshot of test mode (docs/spec/harness.md 5.2, 7.3): a copy of every table of
//! the database and of the asset disk, and the reset that restores it.
//!
//! | | Snapshot |
//! |---|---|
//! | SQLite | the file `<database path>.snapshot`, a copy of the whole database |
//! | Postgres | the schema `oxleaf_snapshot` in the same database: one table per table, and the table `"oxleaf:sequences"` with the state of every sequence |
//! | Asset disk | the directory `<disk root>.snapshot/` |
//!
//! Nothing here names a table: the tables are read from the database's catalog, so every table
//! of the database (Oxleaf's and the framework's, the migrations table excepted) is copied and
//! restored, and the counters that generate sequence numbers are set back with them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use laravel::db::AnyConnection;
use laravel::db::sqlx::pool::PoolConnection;
use laravel::db::sqlx::postgres::Postgres;
use laravel::db::sqlx::sqlite::Sqlite;
use laravel::db::sqlx::{self, AssertSqlSafe, Row as _};

use crate::storage::Backend;

/// The framework's migrations table: never copied, never restored.
const MIGRATIONS: &str = "migrations";

/// The schema of the Postgres snapshot, and the name the SQLite snapshot is attached under.
const SNAPSHOT_SCHEMA: &str = "oxleaf_snapshot";

/// The table of the Postgres snapshot that holds the sequences' state. Its name holds a `:`, so
/// it is never the name of one of the app's tables.
const SEQUENCES: &str = "oxleaf:sequences";

/// The suffix of a SQLite snapshot file and of the asset disk's snapshot directory.
const SUFFIX: &str = ".snapshot";

type Failure = laravel::Error;

/// An SQL identifier in double quotes.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `<path>.snapshot`, beside `path`.
pub(crate) fn beside(path: &Path) -> PathBuf {
    let path: PathBuf = path.components().collect();
    let mut name = path.into_os_string();
    name.push(SUFFIX);
    PathBuf::from(name)
}

// --- The database ------------------------------------------------------------------------------

/// Writes the snapshot of the database behind `connection`, replacing an older one.
pub(crate) async fn write_database(
    backend: Backend,
    connection: &AnyConnection,
) -> Result<(), Failure> {
    match backend {
        Backend::Sqlite => write_sqlite(connection).await,
        Backend::Postgres => write_postgres(connection).await,
    }
}

/// Restores every table of the database behind `connection` from its snapshot, in one
/// transaction. `false` when there is no snapshot; nothing changed then.
pub(crate) async fn restore_database(
    backend: Backend,
    connection: &AnyConnection,
) -> Result<bool, Failure> {
    match backend {
        Backend::Sqlite => restore_sqlite(connection).await,
        Backend::Postgres => restore_postgres(connection).await,
    }
}

/// The file of the main database of a SQLite connection; `None` for an in-memory database.
async fn sqlite_file(native: &mut PoolConnection<Sqlite>) -> Result<Option<PathBuf>, Failure> {
    let rows = sqlx::query("SELECT name, file FROM pragma_database_list")
        .fetch_all(&mut **native)
        .await?;
    for row in rows {
        let name: String = row.try_get("name")?;
        let file: String = row.try_get("file")?;
        if name == "main" && !file.is_empty() {
            return Ok(Some(PathBuf::from(file)));
        }
    }
    Ok(None)
}

async fn write_sqlite(connection: &AnyConnection) -> Result<(), Failure> {
    let mut native = connection.typed::<Sqlite>()?.acquire().await?;
    let file = sqlite_file(&mut native).await?.ok_or_else(|| {
        laravel::Error::msg("an in-memory SQLite database has no place for a fixture snapshot")
    })?;
    let snapshot = beside(&file);
    // Written under another name and renamed, so a snapshot that exists is always complete.
    let mut building = snapshot.clone().into_os_string();
    building.push(".build");
    let building = PathBuf::from(building);
    let _ = std::fs::remove_file(&building);
    sqlx::query("VACUUM INTO ?1")
        .bind(building.to_string_lossy().into_owned())
        .execute(&mut *native)
        .await?;
    std::fs::rename(&building, &snapshot)?;
    Ok(())
}

async fn restore_sqlite(connection: &AnyConnection) -> Result<bool, Failure> {
    // Storage's transactions of this process wait while the tables are replaced.
    let lock = crate::storage::database_write_lock(connection);
    let _guard = lock.lock().await;
    let mut native = connection.typed::<Sqlite>()?.acquire().await?;
    let Some(file) = sqlite_file(&mut native).await? else {
        return Ok(false);
    };
    let snapshot = beside(&file);
    if !snapshot.is_file() {
        return Ok(false);
    }
    // Foreign keys are off for this connection while the rows are replaced, so the order of the
    // tables does not matter; they are on again before the connection goes back to the pool.
    sqlx::raw_sql("PRAGMA foreign_keys = OFF")
        .execute(&mut *native)
        .await?;
    let restored = restore_sqlite_attached(&mut native, &snapshot).await;
    let on = sqlx::raw_sql("PRAGMA foreign_keys = ON")
        .execute(&mut *native)
        .await;
    restored?;
    on?;
    Ok(true)
}

/// Attaches the snapshot, replaces every table's rows in one transaction and detaches it.
async fn restore_sqlite_attached(
    native: &mut PoolConnection<Sqlite>,
    snapshot: &Path,
) -> Result<(), Failure> {
    sqlx::query(AssertSqlSafe(format!(
        "ATTACH DATABASE ?1 AS {}",
        quoted(SNAPSHOT_SCHEMA)
    )))
    .bind(snapshot.to_string_lossy().into_owned())
    .execute(&mut **native)
    .await?;
    let copied = async {
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut **native)
            .await?;
        match copy_sqlite_tables(native).await {
            Ok(()) => {
                sqlx::raw_sql("COMMIT").execute(&mut **native).await?;
                Ok(())
            }
            Err(error) => {
                let _ = sqlx::raw_sql("ROLLBACK").execute(&mut **native).await;
                Err(error)
            }
        }
    }
    .await;
    let detached = sqlx::raw_sql(AssertSqlSafe(format!(
        "DETACH DATABASE {}",
        quoted(SNAPSHOT_SCHEMA)
    )))
    .execute(&mut **native)
    .await;
    copied?;
    detached?;
    Ok(())
}

/// The tables of one schema of a SQLite connection, by name, with whether each is virtual.
/// Shadow tables (an FTS5 table's own storage), SQLite's internal tables and the migrations
/// table are left out.
async fn sqlite_tables(
    native: &mut PoolConnection<Sqlite>,
    schema: &str,
) -> Result<BTreeMap<String, bool>, Failure> {
    let rows = sqlx::query("SELECT name, type FROM pragma_table_list WHERE schema = ?1")
        .bind(schema)
        .fetch_all(&mut **native)
        .await?;
    let mut tables = BTreeMap::new();
    for row in rows {
        let name: String = row.try_get("name")?;
        let kind: String = row.try_get("type")?;
        if name.starts_with("sqlite_") || name == MIGRATIONS {
            continue;
        }
        match kind.as_str() {
            "table" => tables.insert(name, false),
            "virtual" => tables.insert(name, true),
            _ => None,
        };
    }
    Ok(tables)
}

/// The columns of a SQLite table that a row copy writes: every ordinary column, without hidden
/// and generated ones.
async fn sqlite_columns(
    native: &mut PoolConnection<Sqlite>,
    schema: &str,
    table: &str,
) -> Result<Vec<String>, Failure> {
    let rows =
        sqlx::query("SELECT name FROM pragma_table_xinfo(?1, ?2) WHERE hidden = 0 ORDER BY cid")
            .bind(table)
            .bind(schema)
            .fetch_all(&mut **native)
            .await?;
    rows.iter()
        .map(|row| row.try_get::<String, _>("name").map_err(Failure::from))
        .collect()
}

async fn copy_sqlite_tables(native: &mut PoolConnection<Sqlite>) -> Result<(), Failure> {
    let tables = sqlite_tables(native, "main").await?;
    let saved = sqlite_tables(native, SNAPSHOT_SCHEMA).await?;
    for (table, is_virtual) in &tables {
        sqlx::raw_sql(AssertSqlSafe(format!("DELETE FROM main.{}", quoted(table))))
            .execute(&mut **native)
            .await?;
        if !saved.contains_key(table) {
            continue;
        }
        let kept: BTreeSet<String> = sqlite_columns(native, SNAPSHOT_SCHEMA, table)
            .await?
            .into_iter()
            .collect();
        let mut columns: Vec<String> = sqlite_columns(native, "main", table)
            .await?
            .into_iter()
            .filter(|column| kept.contains(column))
            .map(|column| quoted(&column))
            .collect();
        // A virtual table's rows keep their rowids (the FTS5 table of search is joined by it).
        if *is_virtual {
            columns.insert(0, "rowid".to_owned());
        }
        if columns.is_empty() {
            continue;
        }
        let columns = columns.join(", ");
        sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO main.{table} ({columns}) SELECT {columns} FROM {schema}.{table}",
            table = quoted(table),
            schema = quoted(SNAPSHOT_SCHEMA),
        )))
        .execute(&mut **native)
        .await?;
    }
    // The counters of the AUTOINCREMENT keys, last: the inserts above wrote their own.
    if has_sqlite_sequence(native, "main").await? {
        sqlx::raw_sql("DELETE FROM main.sqlite_sequence")
            .execute(&mut **native)
            .await?;
        if has_sqlite_sequence(native, SNAPSHOT_SCHEMA).await? {
            sqlx::raw_sql(AssertSqlSafe(format!(
                "INSERT INTO main.sqlite_sequence (name, seq) SELECT name, seq FROM {}.sqlite_sequence",
                quoted(SNAPSHOT_SCHEMA)
            )))
            .execute(&mut **native)
            .await?;
        }
    }
    Ok(())
}

async fn has_sqlite_sequence(
    native: &mut PoolConnection<Sqlite>,
    schema: &str,
) -> Result<bool, Failure> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_table_list WHERE schema = ?1 AND name = 'sqlite_sequence'",
    )
    .bind(schema)
    .fetch_optional(&mut **native)
    .await?;
    Ok(found.is_some())
}

/// The tables of the app's schema on Postgres, without the migrations table.
async fn postgres_tables(native: &mut PoolConnection<Postgres>) -> Result<Vec<String>, Failure> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'p') AND c.relname <> $1 \
         ORDER BY c.relname",
    )
    .bind(MIGRATIONS)
    .fetch_all(&mut **native)
    .await?;
    Ok(tables)
}

async fn write_postgres(connection: &AnyConnection) -> Result<(), Failure> {
    let mut native = connection.typed::<Postgres>()?.acquire().await?;
    sqlx::raw_sql("BEGIN").execute(&mut *native).await?;
    let written = async {
        let schema = quoted(SNAPSHOT_SCHEMA);
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
        )))
        .execute(&mut *native)
        .await?;
        for table in postgres_tables(&mut native).await? {
            sqlx::raw_sql(AssertSqlSafe(format!(
                "CREATE TABLE {schema}.{table} AS TABLE {table}",
                table = quoted(&table)
            )))
            .execute(&mut *native)
            .await?;
        }
        // The next value every sequence of the app's schema hands out.
        sqlx::raw_sql(AssertSqlSafe(format!(
            "CREATE TABLE {schema}.{sequences} AS \
             SELECT s.sequencename::text AS name, COALESCE(s.last_value, s.start_value) AS last_value, \
             s.last_value IS NOT NULL AS is_called \
             FROM pg_sequences s WHERE s.schemaname = current_schema()",
            sequences = quoted(SEQUENCES)
        )))
        .execute(&mut *native)
        .await?;
        Ok::<(), Failure>(())
    }
    .await;
    finish(&mut native, written).await
}

/// Commits after `result` is Ok, else rolls back and returns the error.
async fn finish(
    native: &mut PoolConnection<Postgres>,
    result: Result<(), Failure>,
) -> Result<(), Failure> {
    match result {
        Ok(()) => {
            sqlx::raw_sql("COMMIT").execute(&mut **native).await?;
            Ok(())
        }
        Err(error) => {
            let _ = sqlx::raw_sql("ROLLBACK").execute(&mut **native).await;
            Err(error)
        }
    }
}

async fn restore_postgres(connection: &AnyConnection) -> Result<bool, Failure> {
    let mut native = connection.typed::<Postgres>()?.acquire().await?;
    let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM pg_namespace WHERE nspname = $1")
        .bind(SNAPSHOT_SCHEMA)
        .fetch_optional(&mut *native)
        .await?;
    if exists.is_none() {
        return Ok(false);
    }
    sqlx::raw_sql("BEGIN").execute(&mut *native).await?;
    let restored = copy_postgres_tables(&mut native).await;
    finish(&mut native, restored).await?;
    Ok(true)
}

async fn copy_postgres_tables(native: &mut PoolConnection<Postgres>) -> Result<(), Failure> {
    let tables = postgres_tables(native).await?;
    if tables.is_empty() {
        return Ok(());
    }
    let schema = quoted(SNAPSHOT_SCHEMA);
    // One statement empties every table, so no foreign key between them is in the way.
    let all: Vec<String> = tables.iter().map(|table| quoted(table)).collect();
    sqlx::raw_sql(AssertSqlSafe(format!("TRUNCATE TABLE {}", all.join(", "))))
        .execute(&mut **native)
        .await?;
    for table in referenced_first(native, &tables).await? {
        // The columns both have, without generated ones. A key column takes the stored value:
        // a serial column, like every `seq` column of Oxleaf (storage.md 2.2), as is; an identity
        // column of an app's own table through `OVERRIDING SYSTEM VALUE`.
        let columns: Vec<String> = sqlx::query_scalar(
            "SELECT a.attname::text FROM pg_attribute a \
             WHERE a.attrelid = to_regclass(quote_ident(current_schema()) || '.' || quote_ident($1)) \
             AND a.attnum > 0 AND NOT a.attisdropped AND a.attgenerated = '' \
             AND EXISTS (SELECT 1 FROM pg_attribute s \
                 WHERE s.attrelid = to_regclass(quote_ident($2) || '.' || quote_ident($1)) \
                 AND s.attname = a.attname AND s.attnum > 0 AND NOT s.attisdropped) \
             ORDER BY a.attnum",
        )
        .bind(&table)
        .bind(SNAPSHOT_SCHEMA)
        .fetch_all(&mut **native)
        .await?;
        if columns.is_empty() {
            continue;
        }
        let columns: Vec<String> = columns.iter().map(|column| quoted(column)).collect();
        let columns = columns.join(", ");
        sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO {table} ({columns}) OVERRIDING SYSTEM VALUE \
             SELECT {columns} FROM {schema}.{table}",
            table = quoted(&table),
        )))
        .execute(&mut **native)
        .await?;
    }
    // The sequences, those of the serial columns among them, continue where they stood when the
    // snapshot was written.
    let stored: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = $1 AND c.relname = $2",
    )
    .bind(SNAPSHOT_SCHEMA)
    .bind(SEQUENCES)
    .fetch_optional(&mut **native)
    .await?;
    if stored.is_some() {
        sqlx::raw_sql(AssertSqlSafe(format!(
            "SELECT setval(to_regclass(quote_ident(current_schema()) || '.' || quote_ident(q.name)), \
             q.last_value, q.is_called) FROM {schema}.{sequences} q \
             WHERE to_regclass(quote_ident(current_schema()) || '.' || quote_ident(q.name)) IS NOT NULL",
            sequences = quoted(SEQUENCES)
        )))
        .execute(&mut **native)
        .await?;
    }
    Ok(())
}

/// `tables` ordered so that a table comes after every other table its foreign keys reference.
/// A cycle keeps the remaining tables in name order (Postgres checks a foreign key at the end of
/// each statement, so a table that references itself needs nothing).
async fn referenced_first(
    native: &mut PoolConnection<Postgres>,
    tables: &[String],
) -> Result<Vec<String>, Failure> {
    let edges: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.relname::text, r.relname::text FROM pg_constraint k \
         JOIN pg_class c ON c.oid = k.conrelid JOIN pg_class r ON r.oid = k.confrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE k.contype = 'f' AND n.nspname = current_schema() AND c.oid <> r.oid",
    )
    .fetch_all(&mut **native)
    .await?;
    let mut needs: BTreeMap<&str, BTreeSet<&str>> = tables
        .iter()
        .map(|table| (table.as_str(), BTreeSet::new()))
        .collect();
    for (table, referenced) in &edges {
        if needs.contains_key(referenced.as_str())
            && let Some(set) = needs.get_mut(table.as_str())
        {
            set.insert(referenced.as_str());
        }
    }
    let mut ordered: Vec<String> = Vec::new();
    while !needs.is_empty() {
        let ready: Vec<&str> = needs
            .iter()
            .filter(|(_, referenced)| referenced.iter().all(|table| !needs.contains_key(table)))
            .map(|(table, _)| *table)
            .collect();
        let next = if ready.is_empty() {
            needs.keys().copied().collect()
        } else {
            ready
        };
        for table in next {
            needs.remove(table);
            ordered.push(table.to_owned());
        }
    }
    Ok(ordered)
}

// --- The asset disk ----------------------------------------------------------------------------

/// Writes the snapshot of the asset disk at `root`: the directory `<root>.snapshot/` gets exactly
/// its files.
pub(crate) fn write_directory(root: &Path) -> std::io::Result<()> {
    let snapshot = beside(root);
    remove_dir(&snapshot)?;
    std::fs::create_dir_all(&snapshot)?;
    if root.is_dir() {
        copy_dir(root, &snapshot)?;
    }
    Ok(())
}

/// Restores the asset disk at `root` from `<root>.snapshot/`: it gets exactly the snapshot's
/// files, and none when there is no snapshot directory.
pub(crate) fn restore_directory(root: &Path) -> std::io::Result<()> {
    remove_dir(root)?;
    std::fs::create_dir_all(root)?;
    let snapshot = beside(root);
    if snapshot.is_dir() {
        copy_dir(&snapshot, root)?;
    }
    Ok(())
}

fn remove_dir(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Copies the files and directories under `from` into the existing directory `to`.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_sits_beside_its_original() {
        assert_eq!(
            beside(Path::new("/tmp/db/t_1.sqlite")),
            Path::new("/tmp/db/t_1.sqlite.snapshot")
        );
        assert_eq!(
            beside(Path::new("/srv/assets/")),
            Path::new("/srv/assets.snapshot")
        );
        assert_eq!(quoted("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn the_asset_disk_gets_exactly_the_snapshot_files_back() {
        let base = crate::testing::paths::harness_subdirectory("tmp")
            .join(format!("snapshot_{}", crate::testing::paths::random_hex()));
        let root = base.join("assets");
        std::fs::create_dir_all(root.join("assets/one")).expect("a directory");
        std::fs::write(root.join("assets/one/logo.png"), b"png").expect("a file");

        write_directory(&root).expect("the snapshot is written");
        std::fs::write(root.join("assets/one/logo.png"), b"changed").expect("a file");
        std::fs::write(root.join("new.txt"), b"new").expect("a file");
        restore_directory(&root).expect("the disk is restored");

        assert_eq!(
            std::fs::read(root.join("assets/one/logo.png")).expect("the file"),
            b"png"
        );
        assert!(!root.join("new.txt").exists());

        std::fs::remove_dir_all(beside(&root)).expect("removed");
        restore_directory(&root).expect("restored to nothing");
        assert_eq!(std::fs::read_dir(&root).expect("the root").count(), 0);
        std::fs::remove_dir_all(&base).expect("cleaned up");
    }
}

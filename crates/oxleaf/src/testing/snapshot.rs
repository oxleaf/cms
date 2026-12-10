//! The fixture snapshot of test mode: a copy of every table of the database and of the asset disk,
//! and the reset that restores it.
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

use laravel::db::{Connection, Row, Transaction};

use super::database::connection_beside;
use crate::storage::{Backend, KitStatement};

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

/// Writes the snapshot of the database behind the app's `connection`, replacing an older one. It
/// runs on a connection of the kit's own beside it (`base_path`: the app's, for a relative SQLite
/// path), so no listener of the app sees its statements.
pub(crate) async fn write_database(
    backend: Backend,
    connection: &Connection,
    base_path: &Path,
) -> Result<(), Failure> {
    let kit = connection_beside(connection, base_path);
    let written = match backend {
        Backend::Sqlite => write_sqlite(&kit).await,
        Backend::Postgres => write_postgres(&kit).await,
    };
    kit.close().await;
    let snapshot = written?;
    // The kit's connection is closed, so the file is complete without a `-wal` beside it.
    if let Some((building, snapshot)) = snapshot {
        remove_sidecars(&snapshot);
        std::fs::rename(&building, &snapshot)?;
    }
    Ok(())
}

/// Restores every table of the database behind the app's `connection` from its snapshot, in one
/// transaction on a connection of the kit's own beside it. `false` when there is no snapshot;
/// nothing changed then.
pub(crate) async fn restore_database(
    backend: Backend,
    connection: &Connection,
    base_path: &Path,
) -> Result<bool, Failure> {
    match backend {
        Backend::Sqlite => {
            // Storage's transactions of this process wait while the tables are replaced.
            let lock = crate::storage::database_write_lock(connection);
            let _guard = lock.lock().await;
            let kit = connection_beside(connection, base_path);
            let restored = restore_sqlite(&kit).await;
            kit.close().await;
            restored
        }
        Backend::Postgres => {
            let kit = connection_beside(connection, base_path);
            let restored = restore_postgres(&kit).await;
            kit.close().await;
            restored
        }
    }
}

/// The value of the column `name` of a row, as text.
fn text(row: &Row, name: &str) -> Result<String, Failure> {
    row.try_get::<String>(name)
}

/// Removes the `-wal` and `-shm` files SQLite may have left beside `path`.
fn remove_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut beside = path.as_os_str().to_owned();
        beside.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(beside));
    }
}

/// The file of the main database of a SQLite connection; `None` for an in-memory database.
async fn sqlite_file(kit: &Connection) -> Result<Option<PathBuf>, Failure> {
    let rows = KitStatement::Connection(kit)
        .rows("SELECT name, file FROM pragma_database_list", Vec::new())
        .await?;
    for row in rows {
        let file = text(&row, "file")?;
        if text(&row, "name")? == "main" && !file.is_empty() {
            return Ok(Some(PathBuf::from(file)));
        }
    }
    Ok(None)
}

/// Writes the snapshot under another name and returns that name and the snapshot's, so the caller
/// renames it once the connection is closed: a snapshot that exists is always complete.
async fn write_sqlite(kit: &Connection) -> Result<Option<(PathBuf, PathBuf)>, Failure> {
    let file = sqlite_file(kit).await?.ok_or_else(|| {
        laravel::Error::msg("an in-memory SQLite database has no place for a fixture snapshot")
    })?;
    let snapshot = beside(&file);
    let mut building = snapshot.clone().into_os_string();
    building.push(".build");
    let building = PathBuf::from(building);
    let _ = std::fs::remove_file(&building);
    KitStatement::Connection(kit)
        .execute(
            "VACUUM INTO $1",
            vec![building.to_string_lossy().into_owned().into()],
        )
        .await?;
    Ok(Some((building, snapshot)))
}

async fn restore_sqlite(kit: &Connection) -> Result<bool, Failure> {
    let Some(file) = sqlite_file(kit).await? else {
        return Ok(false);
    };
    let snapshot = beside(&file);
    if !snapshot.is_file() {
        return Ok(false);
    }
    // Foreign keys are off for the kit's one session while the rows are replaced, so the order of
    // the tables does not matter. They can only change outside a transaction.
    KitStatement::Connection(kit)
        .unprepared("PRAGMA foreign_keys = OFF")
        .await?;
    let restored = restore_sqlite_attached(kit, &snapshot).await;
    let on = KitStatement::Connection(kit)
        .unprepared("PRAGMA foreign_keys = ON")
        .await;
    restored?;
    on?;
    Ok(true)
}

/// What a SQLite restore copies, read before its transaction begins.
struct SqliteCopy {
    /// Every table of the database, in name order, with the columns its rows are copied with;
    /// `None` for a table the snapshot does not have, which is only emptied.
    tables: Vec<(String, Option<String>)>,
    /// Whether the database, and the snapshot, have the counters of the AUTOINCREMENT keys.
    sequences: (bool, bool),
}

/// Attaches the snapshot, replaces every table's rows in one transaction and detaches it.
async fn restore_sqlite_attached(kit: &Connection, snapshot: &Path) -> Result<(), Failure> {
    KitStatement::Connection(kit)
        .execute(
            &format!("ATTACH DATABASE $1 AS {}", quoted(SNAPSHOT_SCHEMA)),
            vec![snapshot.to_string_lossy().into_owned().into()],
        )
        .await?;
    let copied = async {
        let copy = sqlite_copy(kit).await?;
        // The framework begins with a plain `BEGIN`, which takes the database's write lock only
        // at the first write; every statement of this transaction writes, the first included.
        let mut transaction = kit.begin().await?;
        match copy_sqlite_tables(&mut transaction, &copy).await {
            Ok(()) => transaction.commit().await,
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(error)
            }
        }
    }
    .await;
    let detached = KitStatement::Connection(kit)
        .unprepared(&format!("DETACH DATABASE {}", quoted(SNAPSHOT_SCHEMA)))
        .await;
    copied?;
    detached?;
    Ok(())
}

/// The tables of one schema of a SQLite connection, by name, with whether each is virtual.
/// Shadow tables (an FTS5 table's own storage), SQLite's internal tables and the migrations
/// table are left out.
async fn sqlite_tables(kit: &Connection, schema: &str) -> Result<BTreeMap<String, bool>, Failure> {
    let rows = KitStatement::Connection(kit)
        .rows(
            "SELECT name, type FROM pragma_table_list WHERE schema = $1",
            vec![schema.into()],
        )
        .await?;
    let mut tables = BTreeMap::new();
    for row in rows {
        let name = text(&row, "name")?;
        if name.starts_with("sqlite_") || name == MIGRATIONS {
            continue;
        }
        match text(&row, "type")?.as_str() {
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
    kit: &Connection,
    schema: &str,
    table: &str,
) -> Result<Vec<String>, Failure> {
    let rows = KitStatement::Connection(kit)
        .rows(
            "SELECT name FROM pragma_table_xinfo($1, $2) WHERE hidden = 0 ORDER BY cid",
            vec![table.into(), schema.into()],
        )
        .await?;
    rows.iter().map(|row| text(row, "name")).collect()
}

async fn has_sqlite_sequence(kit: &Connection, schema: &str) -> Result<bool, Failure> {
    let rows = KitStatement::Connection(kit)
        .rows(
            "SELECT name FROM pragma_table_list WHERE schema = $1 AND name = 'sqlite_sequence'",
            vec![schema.into()],
        )
        .await?;
    Ok(!rows.is_empty())
}

async fn sqlite_copy(kit: &Connection) -> Result<SqliteCopy, Failure> {
    let saved = sqlite_tables(kit, SNAPSHOT_SCHEMA).await?;
    let mut tables = Vec::new();
    for (table, is_virtual) in sqlite_tables(kit, "main").await? {
        if !saved.contains_key(&table) {
            tables.push((table, None));
            continue;
        }
        let kept: BTreeSet<String> = sqlite_columns(kit, SNAPSHOT_SCHEMA, &table)
            .await?
            .into_iter()
            .collect();
        let mut columns: Vec<String> = sqlite_columns(kit, "main", &table)
            .await?
            .into_iter()
            .filter(|column| kept.contains(column))
            .map(|column| quoted(&column))
            .collect();
        // A virtual table's rows keep their rowids (the FTS5 table of search is joined by it).
        if is_virtual {
            columns.insert(0, "rowid".to_owned());
        }
        let columns = (!columns.is_empty()).then(|| columns.join(", "));
        tables.push((table, columns));
    }
    let sequences = (
        has_sqlite_sequence(kit, "main").await?,
        has_sqlite_sequence(kit, SNAPSHOT_SCHEMA).await?,
    );
    Ok(SqliteCopy { tables, sequences })
}

async fn copy_sqlite_tables(
    transaction: &mut Transaction<'_>,
    copy: &SqliteCopy,
) -> Result<(), Failure> {
    let mut statements = KitStatement::Transaction(transaction);
    for (table, columns) in &copy.tables {
        statements
            .unprepared(&format!("DELETE FROM main.{}", quoted(table)))
            .await?;
        if let Some(columns) = columns {
            statements
                .unprepared(&format!(
                    "INSERT INTO main.{table} ({columns}) SELECT {columns} FROM {schema}.{table}",
                    table = quoted(table),
                    schema = quoted(SNAPSHOT_SCHEMA),
                ))
                .await?;
        }
    }
    // The counters of the AUTOINCREMENT keys, last: the inserts above wrote their own.
    if copy.sequences.0 {
        statements
            .unprepared("DELETE FROM main.sqlite_sequence")
            .await?;
        if copy.sequences.1 {
            statements
                .unprepared(&format!(
                    "INSERT INTO main.sqlite_sequence (name, seq) SELECT name, seq FROM {}.sqlite_sequence",
                    quoted(SNAPSHOT_SCHEMA)
                ))
                .await?;
        }
    }
    Ok(())
}

/// The tables of the app's schema on Postgres, without the migrations table.
async fn postgres_tables(statements: &mut KitStatement<'_, '_>) -> Result<Vec<String>, Failure> {
    let rows = statements
        .rows(
            "SELECT c.relname::text AS name FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'p') \
             AND c.relname <> $1::text ORDER BY c.relname",
            vec![MIGRATIONS.into()],
        )
        .await?;
    rows.iter().map(|row| text(row, "name")).collect()
}

/// Writes the Postgres snapshot in one framework transaction; there is no file to rename.
async fn write_postgres(kit: &Connection) -> Result<Option<(PathBuf, PathBuf)>, Failure> {
    let mut transaction = kit.begin().await?;
    let written = write_postgres_schema(&mut transaction).await;
    finish(transaction, written).await?;
    Ok(None)
}

async fn write_postgres_schema(transaction: &mut Transaction<'_>) -> Result<(), Failure> {
    let mut statements = KitStatement::Transaction(transaction);
    let schema = quoted(SNAPSHOT_SCHEMA);
    statements
        .unprepared(&format!(
            "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
        ))
        .await?;
    for table in postgres_tables(&mut statements).await? {
        statements
            .unprepared(&format!(
                "CREATE TABLE {schema}.{table} AS TABLE {table}",
                table = quoted(&table)
            ))
            .await?;
    }
    // The next value every sequence of the app's schema hands out.
    statements
        .unprepared(&format!(
            "CREATE TABLE {schema}.{sequences} AS \
             SELECT s.sequencename::text AS name, COALESCE(s.last_value, s.start_value) AS last_value, \
             s.last_value IS NOT NULL AS is_called \
             FROM pg_sequences s WHERE s.schemaname = current_schema()",
            sequences = quoted(SEQUENCES)
        ))
        .await
}

/// Commits after `result` is Ok, else rolls back and returns the error.
async fn finish(transaction: Transaction<'_>, result: Result<(), Failure>) -> Result<(), Failure> {
    match result {
        Ok(()) => transaction.commit().await,
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    }
}

async fn restore_postgres(kit: &Connection) -> Result<bool, Failure> {
    let exists = KitStatement::Connection(kit)
        .rows(
            "SELECT 1 AS found FROM pg_namespace WHERE nspname = $1::text",
            vec![SNAPSHOT_SCHEMA.into()],
        )
        .await?;
    if exists.is_empty() {
        return Ok(false);
    }
    let mut transaction = kit.begin().await?;
    let restored = copy_postgres_tables(&mut transaction).await;
    finish(transaction, restored).await?;
    Ok(true)
}

async fn copy_postgres_tables(transaction: &mut Transaction<'_>) -> Result<(), Failure> {
    let mut statements = KitStatement::Transaction(transaction);
    let tables = postgres_tables(&mut statements).await?;
    if tables.is_empty() {
        return Ok(());
    }
    let schema = quoted(SNAPSHOT_SCHEMA);
    // One statement empties every table, so no foreign key between them is in the way.
    let all: Vec<String> = tables.iter().map(|table| quoted(table)).collect();
    statements
        .unprepared(&format!("TRUNCATE TABLE {}", all.join(", ")))
        .await?;
    for table in referenced_first(&mut statements, &tables).await? {
        // The columns both have, without generated ones. A key column takes the stored value: a
        // serial column, like every `seq` column of Oxleaf, as is; an identity column of an app's
        // own table through `OVERRIDING SYSTEM VALUE`.
        let rows = statements
            .rows(
                "SELECT a.attname::text AS name FROM pg_attribute a \
                 WHERE a.attrelid = to_regclass(quote_ident(current_schema()) || '.' || quote_ident($1::text)) \
                 AND a.attnum > 0 AND NOT a.attisdropped AND a.attgenerated = '' \
                 AND EXISTS (SELECT 1 FROM pg_attribute s \
                     WHERE s.attrelid = to_regclass(quote_ident($2::text) || '.' || quote_ident($1::text)) \
                     AND s.attname = a.attname AND s.attnum > 0 AND NOT s.attisdropped) \
                 ORDER BY a.attnum",
                vec![table.as_str().into(), SNAPSHOT_SCHEMA.into()],
            )
            .await?;
        if rows.is_empty() {
            continue;
        }
        let columns = rows
            .iter()
            .map(|row| text(row, "name").map(|column| quoted(&column)))
            .collect::<Result<Vec<String>, Failure>>()?
            .join(", ");
        statements
            .unprepared(&format!(
                "INSERT INTO {table} ({columns}) OVERRIDING SYSTEM VALUE \
                 SELECT {columns} FROM {schema}.{table}",
                table = quoted(&table),
            ))
            .await?;
    }
    // The sequences, those of the serial columns among them, continue where they stood when the
    // snapshot was written.
    let stored = statements
        .rows(
            "SELECT 1 AS found FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = $1::text AND c.relname = $2::text",
            vec![SNAPSHOT_SCHEMA.into(), SEQUENCES.into()],
        )
        .await?;
    if !stored.is_empty() {
        statements
            .unprepared(&format!(
                "SELECT setval(to_regclass(quote_ident(current_schema()) || '.' || quote_ident(q.name)), \
                 q.last_value, q.is_called) FROM {schema}.{sequences} q \
                 WHERE to_regclass(quote_ident(current_schema()) || '.' || quote_ident(q.name)) IS NOT NULL",
                sequences = quoted(SEQUENCES)
            ))
            .await?;
    }
    Ok(())
}

/// `tables` ordered so that a table comes after every other table its foreign keys reference.
/// A cycle keeps the remaining tables in name order (Postgres checks a foreign key at the end of
/// each statement, so a table that references itself needs nothing).
async fn referenced_first(
    statements: &mut KitStatement<'_, '_>,
    tables: &[String],
) -> Result<Vec<String>, Failure> {
    let rows = statements
        .rows(
            "SELECT c.relname::text AS table_name, r.relname::text AS referenced FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid JOIN pg_class r ON r.oid = k.confrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE k.contype = 'f' AND n.nspname = current_schema() AND c.oid <> r.oid",
            Vec::new(),
        )
        .await?;
    let edges = rows
        .iter()
        .map(|row| Ok((text(row, "table_name")?, text(row, "referenced")?)))
        .collect::<Result<Vec<(String, String)>, Failure>>()?;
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
    // The directory itself stays: the framework's local disk keeps a handle to its root, which
    // would point at a deleted directory if the root were removed and created again.
    std::fs::create_dir_all(root)?;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            remove_dir(&entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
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
pub(crate) fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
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

    /// The identity of a directory, which changes when it is removed and created again.
    #[cfg(unix)]
    fn inode(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).expect("the directory").ino()
    }

    #[cfg(not(unix))]
    fn inode(_path: &Path) -> u64 {
        0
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
        let before = inode(&root);
        restore_directory(&root).expect("the disk is restored");
        assert_eq!(inode(&root), before, "the root directory itself is kept");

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

//! The commands of the schema snapshot: `oxleaf:schema:diff`, which a site's CI runs against the
//! committed snapshot, and `oxleaf:schema:snapshot`, which writes it. Both compare the code with a
//! file: they read the description, the sites and the registered migrations, and never the
//! database.

use std::io::Write as _;
use std::path::Path;

use laravel::console::{Command, Console, clap};
use serde_json::{Value, json};

use crate::migrate::{
    ChangeClass, RegisteredMigrations, SchemaDiff, SiteGroupInfo, Snapshot, diff,
};
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;

/// Where the snapshot lives, relative to the working directory.
pub(super) const DEFAULT_PATH: &str = "database/oxleaf-schema.json";

/// The exit code when a breaking change has no migration.
const UNCOVERED: u8 = 10;

/// The exit code of `--strict` when there is any change.
const CHANGED: u8 = 11;

/// The exit code when the snapshot is missing or cannot be read as one.
const NO_SNAPSHOT: u8 = 12;

/// Compare the schema with the committed snapshot.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:schema:diff")]
pub(crate) struct SchemaDiffCommand {
    /// The snapshot file.
    #[arg(long, default_value = DEFAULT_PATH)]
    path: String,
    /// Exit 11 when there is any change.
    #[arg(long)]
    strict: bool,
    /// Print one JSON object instead of the lines.
    #[arg(long)]
    json: bool,
}

impl Command for SchemaDiffCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let code = Current::resolve().await?;
        let snapshot = match read(&self.path) {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => {
                console.error(format!(
                    "No schema snapshot at {}. Run oxleaf:schema:snapshot.",
                    self.path
                ));
                return Ok(NO_SNAPSHOT);
            }
            Err(problem) => {
                console.error(problem);
                return Ok(NO_SNAPSHOT);
            }
        };
        let found = code.diff(&snapshot);

        if self.json {
            console.line(diff_json(&self.path, &found).to_string());
        } else {
            console.line(diff_lines(&found));
        }
        if let Some(hint) = baseline_hint(&self.path, &found) {
            console.error(hint);
        }
        Ok(if !found.uncovered().is_empty() {
            UNCOVERED
        } else if self.strict && !found.changes.is_empty() {
            CHANGED
        } else {
            0
        })
    }
}

/// Write the schema snapshot file.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:schema:snapshot")]
pub(crate) struct SchemaSnapshotCommand {
    /// The snapshot file.
    #[arg(long, default_value = DEFAULT_PATH)]
    path: String,
    /// Write the snapshot even when a breaking change has no migration.
    #[arg(long = "accept-breaking")]
    accept_breaking: bool,
}

impl Command for SchemaSnapshotCommand {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let code = Current::resolve().await?;
        let changes = match read(&self.path) {
            Ok(None) => None,
            Ok(Some(snapshot)) => {
                let found = code.diff(&snapshot);
                if !found.uncovered().is_empty() && !self.accept_breaking {
                    console.line(diff_lines(&found));
                    console.error(format!(
                        "Snapshot unchanged. No file was written to {}. Add a content migration for \
                         the uncovered changes, or use --accept-breaking only if you have verified \
                         that no stored content needs a migration.", self.path
                    ));
                    if let Some(hint) = baseline_hint(&self.path, &found) {
                        console.error(hint);
                    }
                    return Ok(UNCOVERED);
                }
                Some(found.changes.len())
            }
            Err(problem) => {
                console.error(problem);
                return Ok(NO_SNAPSHOT);
            }
        };
        write(Path::new(&self.path), &code.snapshot().to_json()).map_err(|error| {
            laravel::Error::msg(format!("oxleaf: cannot write {}: {error}", self.path))
        })?;
        console.line(match changes {
            None => format!("Wrote {} (first snapshot).", self.path),
            Some(count) => format!(
                "Wrote {} ({count} changes since the last snapshot).",
                self.path
            ),
        });
        Ok(0)
    }
}

/// What the running code declares: the instances of the description, the sites and the registered
/// migrations, which need no database.
struct Current {
    schema: std::sync::Arc<SchemaDescription>,
    site_groups: Vec<SiteGroupInfo>,
    registered: Vec<crate::migrate::MigrationInfo>,
}

impl Current {
    async fn resolve() -> laravel::Result<Current> {
        let schema = laravel::resolve::<SchemaDescription>().await?.into();
        let sites = laravel::resolve::<SiteRegistry>().await?;
        let registered = laravel::resolve::<RegisteredMigrations>().await?;
        Ok(Current {
            schema,
            site_groups: SiteGroupInfo::list(&sites),
            registered: registered.infos(),
        })
    }

    fn diff(&self, snapshot: &Snapshot) -> SchemaDiff {
        diff(snapshot, &self.schema, &self.site_groups, &self.registered)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot::current(&self.schema, &self.site_groups, &self.registered)
    }
}

/// The snapshot at `path`: `None` when no file is there, a message when it cannot be read as a
/// snapshot.
fn read(path: &str) -> Result<Option<Snapshot>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "Cannot read the schema snapshot at {path}: {error}"
            ));
        }
    };
    Snapshot::from_json(&text)
        .map(Some)
        .map_err(|error| format!("Cannot read the schema snapshot at {path}: {error}"))
}

/// Writes `content` to `path` through a temporary file in the same directory that then replaces
/// it, so a reader never sees half a file; creates the directory when needed.
pub(super) fn write(path: &Path, content: &str) -> std::io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(directory)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = directory.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&temporary)?;
    file.write_all(content.as_bytes())
        .and_then(|()| std::fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
}

/// One line per change in key order and the summary line, or exactly `No changes.`.
fn diff_lines(found: &SchemaDiff) -> String {
    if found.changes.is_empty() {
        return "No changes.".to_owned();
    }
    let mut lines: Vec<String> = found
        .changes
        .iter()
        .map(|change| {
            let note = match (&change.class, &change.covered_by) {
                (ChangeClass::Breaking, Some(id)) => format!(" (covered by {id})"),
                (ChangeClass::Breaking, None) => match &change.recorded_migration {
                    Some(id) => format!(" (no migration; {id} is already in the snapshot)"),
                    None => " (no migration)".to_owned(),
                },
                (ChangeClass::Safe, _) if change.reindex => {
                    " (run oxleaf:index:rebuild)".to_owned()
                }
                (ChangeClass::Safe, _) => String::new(),
            };
            format!("{:<10}{}{note}", change.class.wire(), change.key)
        })
        .collect();
    let breaking = breaking(found);
    lines.push(format!(
        "Changes: {} (breaking: {breaking}, without a migration: {}, safe: {})",
        found.changes.len(),
        found.uncovered().len(),
        found.changes.len() - breaking
    ));
    lines.join("\n")
}

/// The baseline hint for the snapshot at `path`, when a change has a recorded migration: a
/// migration that the snapshot already lists covers nothing new, so the developer either restores
/// the snapshot from before it (not released) or adds a new migration (released).
fn baseline_hint(path: &str, found: &SchemaDiff) -> Option<String> {
    found
        .changes
        .iter()
        .any(|change| change.recorded_migration.is_some())
        .then(|| {
            format!(
                "A migration that the snapshot at {path} already lists covers no new change: \
                 only migrations newer than the snapshot count.\n\
                 If it has not been released, restore the snapshot from before it, keep extending \
                 it, and write the snapshot when the change is complete.\n\
                 If it has been released, add a new migration with a new ID: a released migration \
                 does not run again."
            )
        })
}

fn diff_json(path: &str, found: &SchemaDiff) -> Value {
    json!({
        "path": path,
        "changes": found.changes,
        "breaking": breaking(found),
        "uncovered": found.uncovered().len(),
    })
}

fn breaking(found: &SchemaDiff) -> usize {
    found
        .changes
        .iter()
        .filter(|change| change.class == ChangeClass::Breaking)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrate::Change;

    fn change(key: &str, class: ChangeClass, reindex: bool, covered_by: Option<&str>) -> Change {
        Change {
            key: key.to_owned(),
            class,
            reindex,
            covered_by: covered_by.map(str::to_owned),
            recorded_migration: None,
        }
    }

    /// A breaking change without a migration whose key a migration the snapshot lists covers.
    fn recorded(key: &str, id: &str) -> Change {
        Change {
            recorded_migration: Some(id.to_owned()),
            ..change(key, ChangeClass::Breaking, false, None)
        }
    }

    #[test]
    fn the_lines_pad_the_class_and_note_the_migration_or_the_rebuild() {
        let found = SchemaDiff {
            changes: vec![
                change("a.removed", ChangeClass::Breaking, false, None),
                change(
                    "b.narrowed.option.video",
                    ChangeClass::Breaking,
                    false,
                    Some("2026_x"),
                ),
                change("c.added", ChangeClass::Safe, false, None),
                change("d.indexed-added", ChangeClass::Safe, true, None),
                recorded("e.removed", "2026_y"),
            ],
        };

        assert_eq!(
            diff_lines(&found),
            "breaking  a.removed (no migration)\n\
             breaking  b.narrowed.option.video (covered by 2026_x)\n\
             safe      c.added\n\
             safe      d.indexed-added (run oxleaf:index:rebuild)\n\
             breaking  e.removed (no migration; 2026_y is already in the snapshot)\n\
             Changes: 5 (breaking: 3, without a migration: 2, safe: 2)"
        );
        assert_eq!(diff_lines(&SchemaDiff::default()), "No changes.");
    }

    #[test]
    fn the_baseline_hint_comes_only_with_a_recorded_migration() {
        let plain = SchemaDiff {
            changes: vec![change("a.removed", ChangeClass::Breaking, false, None)],
        };
        let found = SchemaDiff {
            changes: vec![recorded("a.removed", "2026_y")],
        };

        assert_eq!(baseline_hint("s.json", &plain), None);
        assert_eq!(baseline_hint("s.json", &SchemaDiff::default()), None);
        assert_eq!(
            baseline_hint("s.json", &found).as_deref(),
            Some(
                "A migration that the snapshot at s.json already lists covers no new change: only \
                 migrations newer than the snapshot count.\n\
                 If it has not been released, restore the snapshot from before it, keep extending \
                 it, and write the snapshot when the change is complete.\n\
                 If it has been released, add a new migration with a new ID: a released migration \
                 does not run again."
            )
        );
    }

    #[test]
    fn the_json_names_the_path_the_changes_and_the_counts() {
        let found = SchemaDiff {
            changes: vec![change("a.removed", ChangeClass::Breaking, false, None)],
        };

        assert_eq!(
            diff_json("s.json", &found).to_string(),
            "{\"path\":\"s.json\",\"changes\":[{\"key\":\"a.removed\",\"class\":\"breaking\",\
             \"reindex\":false,\"covered_by\":null}],\"breaking\":1,\"uncovered\":1}"
        );
    }

    #[test]
    fn the_json_names_a_recorded_migration_only_where_there_is_one() {
        let found = SchemaDiff {
            changes: vec![
                change("a.removed", ChangeClass::Breaking, false, None),
                recorded("b.removed", "2026_y"),
            ],
        };

        assert_eq!(
            diff_json("s.json", &found).to_string(),
            "{\"path\":\"s.json\",\"changes\":[{\"key\":\"a.removed\",\"class\":\"breaking\",\
             \"reindex\":false,\"covered_by\":null},{\"key\":\"b.removed\",\"class\":\"breaking\",\
             \"reindex\":false,\"covered_by\":null,\"recorded_migration\":\"2026_y\"}],\
             \"breaking\":2,\"uncovered\":2}"
        );
    }

    #[test]
    fn a_write_replaces_the_file_and_creates_the_directory() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/harness/tmp")
            .join(format!("snapshot-write-{}", std::process::id()));
        let path = root.join("database").join("s.json");

        write(&path, "one\n").expect("written");
        write(&path, "two\n").expect("replaced");

        assert_eq!(std::fs::read_to_string(&path).expect("read"), "two\n");
        let names: Vec<String> = std::fs::read_dir(path.parent().expect("a directory"))
            .expect("listed")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["s.json"]);
        let temporary = path.with_file_name(format!(".s.json.{}.tmp", std::process::id()));
        std::fs::write(&temporary, "unrelated").expect("existing file");
        let error = write(&path, "three\n").expect_err("do not reuse another writer's file");
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&temporary).unwrap(), "unrelated");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two\n");
        std::fs::remove_dir_all(&root).expect("removed");
    }
}

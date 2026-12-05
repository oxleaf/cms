//! The fixture commands (docs/spec/harness.md 7.3): `oxleaf:fixture:load`, `oxleaf:fixture:snapshot`,
//! `oxleaf:fixture:reset` and `oxleaf:fixture:ids`. They exist only with the cargo feature
//! `testing`, and each exits with code 13 and `test mode is off` unless `OXLEAF_TEST_MODE=1`.
//!
//! They share their work with test mode (`crate::testing::mode`): the snapshot and the reset of
//! test mode's reset endpoint (harness.md 5.2), and the id map of the `ux` seed. Success lines go to standard
//! output, failure lines to standard error.

use std::path::PathBuf;
use std::sync::Arc;

use laravel::console::{Command, Commands, Console, clap};

use crate::install::OxleafConfig;
use crate::testing::mode::{self, LoadFailure, ResetFailure};

/// The exit code of every fixture command without test mode.
const TEST_MODE_OFF: u8 = 13;

/// Registers the four commands.
pub(super) fn register(commands: &mut Commands) {
    commands.add::<FixtureLoad>();
    commands.add::<FixtureSnapshot>();
    commands.add::<FixtureReset>();
    commands.add::<FixtureIds>();
}

/// Whether test mode is on; prints `test mode is off` when it is not.
async fn test_mode(console: &mut Console) -> bool {
    let on = match laravel::resolve::<OxleafConfig>().await {
        Ok(config) => {
            let config: Arc<OxleafConfig> = config.into();
            config.test_mode
        }
        Err(_) => false,
    };
    if !on {
        console.error("test mode is off");
    }
    on
}

/// Load a seed into an empty, migrated database and write the fixture snapshot.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:fixture:load")]
pub(super) struct FixtureLoad {
    /// The seed: `ux`, or one the app registered.
    seed: String,
}

impl Command for FixtureLoad {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !test_mode(console).await {
            return Ok(TEST_MODE_OFF);
        }
        Ok(match mode::load(&self.seed).await {
            Ok(loaded) => {
                console.line(format!(
                    "loaded {}: {} leaves, {} assets, {} users",
                    self.seed, loaded.leaves, loaded.assets, loaded.users
                ));
                0
            }
            Err(LoadFailure::UnknownSeed) => {
                console.error(format!("unknown seed: {}", self.seed));
                2
            }
            Err(LoadFailure::NotMigrated) => {
                console.error("run the migrations first");
                10
            }
            Err(LoadFailure::NotEmpty) => {
                console.error("the database is not empty");
                11
            }
            Err(LoadFailure::DoesNotFit(problem)) => {
                console.error(format!("seed does not fit this app's schema: {problem}"));
                12
            }
            Err(LoadFailure::Failed(error)) => return Err(error),
        })
    }
}

/// Write the fixture snapshot of the current state: every table and the asset disk.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:fixture:snapshot")]
pub(super) struct FixtureSnapshot;

impl Command for FixtureSnapshot {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !test_mode(console).await {
            return Ok(TEST_MODE_OFF);
        }
        mode::write_snapshot().await?;
        console.line("snapshot written");
        Ok(0)
    }
}

/// Restore the fixture snapshot, as the reset of test mode does.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:fixture:reset")]
pub(super) struct FixtureReset;

impl Command for FixtureReset {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !test_mode(console).await {
            return Ok(TEST_MODE_OFF);
        }
        match mode::reset().await {
            Ok(()) => {
                console.line("reset");
                Ok(0)
            }
            Err(ResetFailure::NoSnapshot) => {
                console.error("no fixture snapshot");
                Ok(10)
            }
            Err(ResetFailure::Failed(error)) => Err(error),
        }
    }
}

/// Print, write or check the id map of the ux seed.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:fixture:ids")]
pub(super) struct FixtureIds {
    /// Write the map to this file instead of printing it.
    #[arg(long, conflicts_with = "check")]
    out: Option<PathBuf>,
    /// Compare the map with this file; exit 10 when they differ.
    #[arg(long)]
    check: Option<PathBuf>,
}

impl Command for FixtureIds {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !test_mode(console).await {
            return Ok(TEST_MODE_OFF);
        }
        let map = crate::testing::ux::fixture_ids_json();
        if let Some(path) = &self.check {
            let same = std::fs::read_to_string(path).is_ok_and(|text| text == map);
            if !same {
                console.error(format!("fixture ids differ: {}", path.display()));
                return Ok(10);
            }
            return Ok(0);
        }
        if let Some(path) = &self.out {
            std::fs::write(path, &map).map_err(|error| {
                laravel::Error::msg(format!("oxleaf: cannot write {}: {error}", path.display()))
            })?;
            return Ok(0);
        }
        // `console.line` ends the line itself; the map ends with its newline.
        console.line(map.trim_end_matches('\n'));
        Ok(0)
    }
}

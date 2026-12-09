//! The deploy command: `oxleaf:deploy`, which runs the three deploy steps after the database
//! migrations, in this order and in its own process: `oxleaf:content:migrate`,
//! `oxleaf:index:rebuild` and `oxleaf:assets:transforms`. It is not an action: it needs no
//! principal and writes no audit entry of its own.
//!
//! The framework has no call to run a command by name from another command, so each step is the
//! step's own command struct with its defaults, whose `handle` runs in this command's context and
//! console. The steps print what they print when run alone.

use std::sync::Arc;

use laravel::console::{Command, Console, clap};

use super::assets::AssetsTransforms;
use super::content::ContentMigrate;
use super::storage::IndexRebuild;
use crate::migrate::Migrations;
use crate::storage::Storage;

/// The exit code of `--check` when a content migration is pending or an index is stale.
const PENDING: u8 = 10;

/// Run the deploy steps in order: the pending content migrations, the index rebuild and the
/// derivative planning.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:deploy")]
pub(crate) struct Deploy {
    /// Report what is pending and change nothing; exit 10 when something is.
    #[arg(long)]
    check: bool,
}

impl Command for Deploy {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if self.check {
            return check(console).await;
        }
        let code = step(console, ContentMigrate::default()).await?;
        if code != 0 {
            return Ok(code);
        }
        let code = step(console, IndexRebuild::default()).await?;
        if code != 0 {
            return Ok(code);
        }
        let code = step(console, AssetsTransforms::default()).await?;
        if code != 0 {
            return Ok(code);
        }
        console.line("Deploy steps complete.");
        Ok(0)
    }
}

/// Prints `==> <name>` and runs the step's command, returning its exit code.
async fn step<C: Command>(console: &mut Console, command: C) -> laravel::Result<u8> {
    let definition = <C as clap::CommandFactory>::command();
    console.line(format!("==> {}", definition.get_name()));
    command.handle(console).await
}

/// `--check`: the number of pending content migrations and whether an index is stale.
async fn check(console: &mut Console) -> laravel::Result<u8> {
    let pending = laravel::resolve::<Migrations>()
        .await?
        .pending()
        .await
        .map_err(|error| laravel::Error::msg(format!("oxleaf: {error}")))?;
    let storage: Arc<dyn Storage> = laravel::resolve::<dyn Storage>().await?.into();
    let status = storage
        .index_status()
        .await
        .map_err(|error| laravel::Error::msg(format!("oxleaf: {error}")))?;
    let stale = status.site_layout_stale || !status.stale_content_types.is_empty();
    console.line(format!(
        "pending content migrations: {}\nstale indexes: {}",
        pending.len(),
        if stale { "yes" } else { "no" }
    ));
    Ok(if pending.is_empty() && !stale {
        0
    } else {
        PENDING
    })
}

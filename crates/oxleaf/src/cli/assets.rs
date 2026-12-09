//! The command of the asset library: `oxleaf:assets:transforms`. It is not an action: it needs no
//! principal and writes no audit entry.

use laravel::console::{Command, Console, clap};

use crate::asset::{TransformsReport, TransformsRun, run_transforms};
use crate::id::AssetId;

/// The exit code of `--sync` when a derivative failed.
const FAILED: u8 = 10;

/// Re-plan, generate, prune and retry the derivatives of the asset library after a deploy.
#[derive(clap::Parser, Debug, Default)]
#[command(name = "oxleaf:assets:transforms")]
pub(crate) struct AssetsTransforms {
    /// Generate the pending derivatives in this process instead of queueing them.
    #[arg(long)]
    sync: bool,
    /// Also delete the derivatives that are no longer planned, and their objects.
    #[arg(long)]
    prune: bool,
    /// First set every failed derivative back to pending.
    #[arg(long = "retry-failed")]
    retry_failed: bool,
    /// Only this asset.
    #[arg(long, value_name = "ASSET ID")]
    asset: Option<String>,
}

impl Command for AssetsTransforms {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let output = super::output::Output::new(false);
        let asset = match self.asset.as_deref().map(str::parse::<AssetId>) {
            None => None,
            Some(Ok(asset)) => Some(asset),
            Some(Err(error)) => {
                let error = crate::action::Error::invalid_input(
                    "/asset",
                    "format",
                    format!("--asset is not an asset identifier: {error}"),
                );
                return Ok(output.error(console, &error));
            }
        };
        let run = TransformsRun {
            sync: self.sync,
            prune: self.prune,
            retry_failed: self.retry_failed,
            asset,
        };
        match run_transforms(run).await {
            Ok(report) => {
                console.line(lines(&report));
                Ok(if self.sync && report.failed > 0 {
                    FAILED
                } else {
                    0
                })
            }
            Err(error) => Ok(output.error(console, &error)),
        }
    }
}

/// The four counters, one per line.
fn lines(report: &TransformsReport) -> String {
    format!(
        "planned: {}\ngenerated: {}\nfailed: {}\npruned: {}",
        report.planned, report.generated, report.failed, report.pruned
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counters_are_one_line_each_in_their_order() {
        let report = TransformsReport {
            planned: 4,
            generated: 3,
            failed: 1,
            pruned: 2,
        };
        assert_eq!(
            lines(&report),
            "planned: 4\ngenerated: 3\nfailed: 1\npruned: 2"
        );
    }
}

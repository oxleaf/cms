//! The command of the content migrations: `oxleaf:content:migrate`, the deploy step that runs the
//! pending migrations after the database migrations. It is not an action: it needs no principal
//! and writes no audit entry.

use laravel::console::{Command, Console, clap};
use serde_json::{Value, json};

use crate::migrate::{
    AppliedMigration, DocProblem, DocVariant, MigrationFailure, Migrations, RunOptions,
};

/// The exit code when a migration failed.
const FAILED: u8 = 10;

/// The exit code when `--verify` found problems.
const PROBLEMS: u8 = 11;

/// Run the pending content migrations.
#[derive(clap::Parser, Debug, Default)]
#[command(name = "oxleaf:content:migrate")]
pub(crate) struct ContentMigrate {
    /// Run every migration and roll it back; report what would change.
    #[arg(long = "dry-run")]
    dry_run: bool,
    /// Afterwards, list the save-tier problems of every working draft and live version; exit 11
    /// when there are any.
    #[arg(long)]
    verify: bool,
    /// Print one JSON object instead of the lines.
    #[arg(long)]
    json: bool,
}

impl Command for ContentMigrate {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let migrations = laravel::resolve::<Migrations>().await?;
        let outcome = migrations
            .run_pending(RunOptions {
                dry_run: self.dry_run,
            })
            .await;
        let (applied, failure) = match outcome {
            Ok(report) => (report.applied, None),
            Err(failure) => (failure.applied_before.clone(), Some(failure)),
        };
        let problems = if self.verify && failure.is_none() {
            migrations.verify().await.map_err(failed)?
        } else {
            Vec::new()
        };

        if self.json {
            let pending = migrations.pending().await.map_err(failed)?;
            let output = json!({
                "applied": applied.iter().map(applied_json).collect::<Vec<Value>>(),
                "pending": pending,
                "problems": problems.iter().map(problem_json).collect::<Vec<Value>>(),
            });
            console.line(output.to_string());
        } else {
            let mut lines: Vec<String> = applied.iter().map(applied_line).collect();
            if failure.is_none() {
                if applied.is_empty() {
                    lines.push("Nothing to migrate.".to_owned());
                } else {
                    lines.push(format!("Done. {} migrations applied.", applied.len()));
                }
            }
            lines.extend(problems.iter().map(problem_line));
            if !lines.is_empty() {
                console.line(lines.join("\n"));
            }
        }

        if let Some(failure) = failure {
            console.error(failure_line(&failure));
            return Ok(FAILED);
        }
        Ok(if problems.is_empty() { 0 } else { PROBLEMS })
    }
}

/// An error the command cannot report in its own terms, with Oxleaf's prefix.
fn failed(error: crate::Error) -> laravel::Error {
    laravel::Error::msg(format!("oxleaf: {error}"))
}

/// `Migrated <id>: <d> documents, <r> revisions`.
fn applied_line(applied: &AppliedMigration) -> String {
    format!(
        "Migrated {}: {} documents, {} revisions",
        applied.id, applied.documents_changed, applied.revisions_changed
    )
}

fn applied_json(applied: &AppliedMigration) -> Value {
    json!({
        "id": applied.id,
        "documents_changed": applied.documents_changed,
        "revisions_changed": applied.revisions_changed,
    })
}

/// `<leaf id> <site> <variant> <path>: <key>`.
fn problem_line(found: &DocProblem) -> String {
    format!(
        "{} {} {} {}: {}",
        found.leaf,
        found.site,
        variant_name(found.variant),
        found.problem.path,
        found.problem.key
    )
}

fn problem_json(found: &DocProblem) -> Value {
    json!({
        "leaf": found.leaf,
        "site": found.site,
        "variant": variant_name(found.variant),
        "problem": found.problem,
    })
}

/// `Migration <id> failed at leaf <leaf id>, site <site>, <variant>: <message>`, or without the
/// place when the failure was not at a stored copy.
fn failure_line(failure: &MigrationFailure) -> String {
    match (&failure.leaf, &failure.site, &failure.variant) {
        (Some(leaf), Some(site), Some(variant)) => format!(
            "Migration {} failed at leaf {leaf}, site {site}, {}: {}",
            failure.id,
            variant_name(*variant),
            failure.message
        ),
        _ => format!("Migration {} failed: {}", failure.id, failure.message),
    }
}

/// The name of a stored copy in the command's output: one word, so a problem line splits at its
/// spaces.
fn variant_name(variant: DocVariant) -> String {
    match variant {
        DocVariant::WorkingDraft => "working_draft".to_owned(),
        DocVariant::LiveVersion => "live_version".to_owned(),
        DocVariant::ScheduledSnapshot => "scheduled_snapshot".to_owned(),
        DocVariant::Revision(number) => format!("revision_{number}"),
    }
}

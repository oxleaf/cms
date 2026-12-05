//! The commands of storage (docs/spec/storage.md 8.6, 13.3): `oxleaf:index:rebuild` and
//! `oxleaf:storage:stats`. Neither is an action: they need no principal and write no audit
//! entry; the rebuild changes derived rows only, the statistics change nothing.

use std::sync::Arc;

use laravel::console::{Command, Console, clap};
use serde_json::{Value, json};

use crate::storage::{
    DocStats, IndexStatus, RebuildOptions, RebuildReport, Storage, StorageError, rebuild,
};

/// The exit code of `--check` when something is stale (8.6).
const STALE: u8 = 10;

/// Rebuild the index tables, the relation index and the search index.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:index:rebuild")]
pub(crate) struct IndexRebuild {
    /// Rebuild only this content type. Repeatable.
    #[arg(long = "content-type")]
    content_type: Vec<String>,
    /// Also rebuild what is current.
    #[arg(long)]
    force: bool,
    /// Report what is stale and change nothing; exit 10 when something is.
    #[arg(long)]
    check: bool,
    /// Print the report as one JSON object.
    #[arg(long)]
    json: bool,
}

impl Command for IndexRebuild {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let storage: Arc<dyn Storage> = laravel::resolve::<dyn Storage>().await?.into();
        let options = RebuildOptions {
            content_types: (!self.content_type.is_empty()).then(|| self.content_type.clone()),
            force: self.force,
            check_only: self.check,
        };
        let report = match rebuild(&*storage, options).await {
            Ok(report) => report,
            Err(StorageError::UnknownContentType { content_type }) => {
                console.error(format!("unknown content type: {content_type}"));
                return Ok(2);
            }
            Err(error) => return Err(laravel::Error::msg(format!("oxleaf: {error}"))),
        };
        Ok(self.print(console, &report))
    }
}

impl IndexRebuild {
    /// Prints the outcome as the table of 8.6 has it and returns the exit code.
    fn print(&self, console: &mut Console, report: &RebuildReport) -> u8 {
        let mut lines = Vec::new();
        let mut code = 0;
        if self.check {
            let selected = |content_type: &&String| {
                self.content_type.is_empty() || self.content_type.contains(content_type)
            };
            for content_type in report
                .stale_before
                .stale_content_types
                .iter()
                .filter(selected)
            {
                lines.push(format!("stale: {content_type}"));
            }
            if report.stale_before.site_layout_stale {
                lines.push("stale: site layout".to_owned());
            }
            if !lines.is_empty() {
                code = STALE;
            }
        } else {
            for rebuilt in &report.rebuilt {
                lines.push(format!(
                    "rebuilt {}: {} leaves, {} documents",
                    rebuilt.content_type, rebuilt.leaves, rebuilt.documents
                ));
            }
            if report.site_layout_rebuilt {
                lines.push(format!(
                    "rebuilt site layout: {} placeholders added",
                    report.placeholders_added
                ));
            }
            if !lines.is_empty() {
                lines.push("index rebuild complete".to_owned());
            }
        }
        if self.json {
            console.line(report_json(report).to_string());
        } else if lines.is_empty() {
            console.line("indexes are current");
        } else {
            console.line(lines.join("\n"));
        }
        code
    }
}

/// The `RebuildReport` as one JSON object with snake-case keys (8.6).
fn report_json(report: &RebuildReport) -> Value {
    json!({
        "stale_before": status_json(&report.stale_before),
        "rebuilt": report
            .rebuilt
            .iter()
            .map(|rebuilt| json!({
                "content_type": rebuilt.content_type,
                "leaves": rebuilt.leaves,
                "documents": rebuilt.documents,
            }))
            .collect::<Vec<Value>>(),
        "site_layout_rebuilt": report.site_layout_rebuilt,
        "placeholders_added": report.placeholders_added,
    })
}

fn status_json(status: &IndexStatus) -> Value {
    json!({
        "stale_content_types": status.stale_content_types,
        "site_layout_stale": status.site_layout_stale,
    })
}

/// Print storage statistics as one JSON object (revision growth); changes nothing.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:storage:stats")]
pub(crate) struct StorageStats;

impl Command for StorageStats {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let storage: Arc<dyn Storage> = laravel::resolve::<dyn Storage>().await?.into();
        let stats = storage
            .stats()
            .await
            .map_err(|error| laravel::Error::msg(format!("oxleaf: {error}")))?;
        let docs = |stats: DocStats| json!({ "count": stats.count, "bytes": stats.bytes });
        let output = json!({
            "backend": stats.backend.as_str(),
            "leaves": stats.leaves,
            "leaves_in_trash": stats.leaves_in_trash,
            "localizations": stats.localizations,
            "placeholders": stats.placeholders,
            "drafts": docs(stats.drafts),
            "live": docs(stats.live),
            "scheduled": docs(stats.scheduled),
            "revisions": docs(stats.revisions),
            "relation_rows": stats.relation_rows,
            "index_rows": stats.index_rows,
            "search_docs": stats.search_docs,
            "database_bytes": stats.database_bytes,
        });
        console.line(output.to_string());
        Ok(0)
    }
}

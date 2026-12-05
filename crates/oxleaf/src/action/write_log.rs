//! The write log (docs/spec/actions.md 10): the list behind the test-mode endpoint `actions`
//! (docs/spec/harness.md 5.4).
//!
//! The dispatcher records one entry per dispatch that committed a change, after the commit and
//! after the events (3.4 step 10): every action and every system operation. A failed dispatch, a
//! no-op, a read and every operation outside the dispatcher record nothing. The log lives in
//! memory, per app, and only with the cargo feature `testing` and `OXLEAF_TEST_MODE=1`;
//! otherwise nothing is kept and [`WriteLog::entries`] is empty.

use std::sync::{Mutex, PoisonError};

use laravel::time::Timestamp;
use serde::Serialize;

use super::error::time_text;
use super::{Actor, Source};
use crate::id::{AssetId, LeafId};

/// One recorded write (actions.md 10).
///
/// Its JSON form is the shape of docs/spec/admin-ux.md 7.3, in camel case; `leafId`, `assetId`
/// and `site` are left out when the entry has none:
///
/// ```json
/// { "action": "UpdateLeaf", "actor": { "kind": "user", "user": "0b7c…" }, "source": "admin",
///   "leafId": "9f3e…", "site": "demo-en", "at": "2026-12-01T12:00:00Z" }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WriteLogEntry {
    /// The struct name: `"UpdateLeaf"`, `"PublishScheduled"`.
    pub action: &'static str,
    /// The bare form of actions.md 2.2.
    pub actor: Actor,
    pub source: Source,
    /// From the audit draft's target, when it is a leaf.
    #[serde(rename = "leafId", skip_serializing_if = "Option::is_none")]
    pub leaf: Option<LeafId>,
    /// From the audit draft's target, when it is an asset.
    #[serde(rename = "assetId", skip_serializing_if = "Option::is_none")]
    pub asset: Option<AssetId>,
    /// The audit draft's site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// The dispatch's now.
    #[serde(serialize_with = "wire_time")]
    pub at: Timestamp,
}

fn wire_time<S: serde::Serializer>(at: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&time_text(*at))
}

/// The write log of one app: a singleton of its container (`resolve::<WriteLog>()`).
#[derive(Debug)]
pub struct WriteLog {
    /// Whether entries are kept: the cargo feature `testing` and `OXLEAF_TEST_MODE=1`.
    keep: bool,
    entries: Mutex<Vec<WriteLogEntry>>,
}

/// The app's write log, which keeps entries only in test mode (rule 5), read from test mode's own
/// section, which no app can change.
#[cfg(feature = "testing")]
#[laravel::container::singleton]
async fn write_log(
    mode: laravel::config::Section<crate::install::TestModeConfig>,
) -> laravel::Result<WriteLog> {
    Ok(WriteLog::new(mode.on))
}

/// The app's write log, which keeps nothing: test mode does not exist without the cargo feature
/// `testing`.
#[cfg(not(feature = "testing"))]
#[laravel::container::singleton]
async fn write_log() -> laravel::Result<WriteLog> {
    Ok(WriteLog::new(false))
}

impl WriteLog {
    /// A log that keeps its entries when `keep` is true.
    pub(crate) fn new(keep: bool) -> WriteLog {
        WriteLog {
            keep,
            entries: Mutex::new(Vec::new()),
        }
    }

    /// The entries, oldest first (in commit order).
    #[must_use]
    pub fn entries(&self) -> Vec<WriteLogEntry> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Removes every entry (the test-mode reset, docs/spec/harness.md 5.2).
    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Records one committed write, when the log keeps entries.
    pub(crate) fn record(&self, entry: WriteLogEntry) {
        if self.keep {
            self.entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::id::UserId;

    fn entry(leaf: Option<LeafId>, site: Option<&str>) -> WriteLogEntry {
        let user: UserId = "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("an id");
        WriteLogEntry {
            action: "UpdateLeaf",
            actor: Actor::User { user },
            source: Source::Admin,
            leaf,
            asset: None,
            site: site.map(str::to_owned),
            at: "2026-12-01T12:00:00Z".parse().expect("a time"),
        }
    }

    #[test]
    fn the_json_form_is_the_shape_of_admin_ux_7_3() {
        let leaf: LeafId = "9f3e0000-0000-4000-8000-000000000002"
            .parse()
            .expect("an id");

        assert_eq!(
            serde_json::to_value(entry(Some(leaf), Some("demo-en"))).expect("serializes"),
            json!({
                "action": "UpdateLeaf",
                "actor": { "kind": "user", "user": "0b7c0000-0000-4000-8000-000000000001" },
                "source": "admin",
                "leafId": "9f3e0000-0000-4000-8000-000000000002",
                "site": "demo-en",
                "at": "2026-12-01T12:00:00Z"
            })
        );
        assert_eq!(
            serde_json::to_value(entry(None, None)).expect("serializes"),
            json!({
                "action": "UpdateLeaf",
                "actor": { "kind": "user", "user": "0b7c0000-0000-4000-8000-000000000001" },
                "source": "admin",
                "at": "2026-12-01T12:00:00Z"
            })
        );
    }

    #[test]
    fn a_log_that_does_not_keep_stays_empty() {
        let kept = WriteLog::new(true);
        let dropped = WriteLog::new(false);

        kept.record(entry(None, None));
        dropped.record(entry(None, None));

        assert_eq!(kept.entries().len(), 1);
        assert!(dropped.entries().is_empty());
        kept.clear();
        assert!(kept.entries().is_empty());
    }
}

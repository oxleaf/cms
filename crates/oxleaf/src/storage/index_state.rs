//! Staleness of the derived rows (docs/spec/storage.md 8.6): `oxleaf_index_state` holds, per
//! scope (a content type, or `*` for the site layout), the fingerprint the derived rows of that
//! scope were built with.
//!
//! Storage reads the table on the first read or write that needs it, never during boot, so that
//! `migrate` can run on a database without Oxleaf tables. A scope whose stored fingerprint equals
//! the current one is current. A scope without a row is current, and its row is written, when no
//! stored leaf belongs to it (for `*`: when `oxleaf_leaves` is empty). Every other scope is
//! stale.
//!
//! Every `create_leaf` first records the scopes that have no row and no leaf, so the first write
//! into an empty database marks every scope current before a leaf exists: a seed loaded through
//! the primitives leaves nothing stale (docs/spec/harness.md 7.1 rule 4).

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use laravel::time::Timestamp;

use laravel::db::Value;

use super::exec::{Exec, Shared};
use super::{IndexStatus, StorageError};
use crate::query::QueryError;

/// The scope of the site layout.
pub(crate) const LAYOUT_SCOPE: &str = "*";

/// The content types this process found current, so that a query does not read
/// `oxleaf_index_state` every time. Only "current" is remembered: a stale scope is read again
/// before a query fails, so a rebuild by another process is noticed without a restart. A clone
/// shares the set, so after-commit work can change it.
#[derive(Clone, Debug, Default)]
pub(crate) struct CurrentScopes(Arc<Mutex<HashSet<String>>>);

impl CurrentScopes {
    fn contains(&self, scope: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(scope)
    }

    fn remember(&self, scopes: impl IntoIterator<Item = String>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(scopes);
    }

    /// Forgets what this process found: a write that marks scopes stale (`rename_content_type`)
    /// calls it, so later queries read the table again.
    pub(crate) fn forget(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

/// Every scope of the app with its current fingerprint: the content types of the schema in
/// ascending order, then `*`.
pub(crate) fn scopes(shared: &Shared) -> Vec<(String, String)> {
    let mut scopes: Vec<(String, String)> = shared
        .plan
        .content_types()
        .map(|content_type| {
            (
                content_type.to_owned(),
                shared.plan.fingerprint(content_type),
            )
        })
        .collect();
    scopes.push((LAYOUT_SCOPE.to_owned(), shared.layout.clone()));
    scopes
}

/// Writes the row of every scope that has none and to which no stored leaf belongs, with its
/// current fingerprint and the time `at`; returns the scopes it wrote. One statement.
pub(crate) async fn record_empty_scopes(
    exec: &mut Exec<'_>,
    at: Timestamp,
) -> Result<Vec<String>, StorageError> {
    let shared = exec.shared();
    let scopes = scopes(shared);
    let mut binds: Vec<Value<'_>> = vec![at.into(), LAYOUT_SCOPE.into()];
    let mut selects = Vec::with_capacity(scopes.len());
    for (scope, fingerprint) in scopes {
        let n = binds.len();
        selects.push(format!(
            "SELECT CAST(${} AS text) AS scope, CAST(${} AS text) AS fingerprint",
            n + 1,
            n + 2
        ));
        binds.push(scope.into());
        binds.push(fingerprint.into());
    }
    let sql = format!(
        "INSERT INTO oxleaf_index_state (scope, fingerprint, rebuilt_at) \
         SELECT s.scope, s.fingerprint, $1 FROM ({}) s \
         WHERE NOT EXISTS (SELECT 1 FROM oxleaf_index_state x WHERE x.scope = s.scope) \
         AND NOT EXISTS (SELECT 1 FROM oxleaf_leaves l WHERE s.scope = $2 OR l.content_type = s.scope) \
         ON CONFLICT (scope) DO NOTHING RETURNING scope",
        selects.join(" UNION ALL "),
    );
    exec.insert_returning(&sql, binds).await
}

/// Which scopes are stale (8.6): reads `oxleaf_index_state` and writes the rows of scopes that
/// have none and no leaf, at the app clock's time. One statement, two when a row was missing. The
/// scopes it found current are remembered once what it read is committed: at once outside a
/// transaction, else after the outermost commit.
pub(crate) async fn status(exec: &mut Exec<'_>) -> Result<IndexStatus, StorageError> {
    let shared = exec.shared();
    let stored: BTreeMap<String, String> = exec
        .fetch_all::<(String, String)>(
            "SELECT scope, fingerprint FROM oxleaf_index_state",
            Vec::new(),
        )
        .await?
        .into_iter()
        .collect();
    let scopes = scopes(shared);
    let missing = scopes.iter().any(|(scope, _)| !stored.contains_key(scope));
    let recorded: HashSet<String> = if missing {
        record_empty_scopes(exec, shared.clock.now())
            .await?
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };

    let mut status = IndexStatus::default();
    let mut current = Vec::new();
    for (scope, fingerprint) in scopes {
        let is_current = match stored.get(&scope) {
            Some(stored) => *stored == fingerprint,
            None => recorded.contains(&scope),
        };
        if scope == LAYOUT_SCOPE {
            status.site_layout_stale = !is_current;
        } else if is_current {
            current.push(scope);
        } else {
            status.stale_content_types.push(scope);
        }
    }
    status.stale_content_types.sort();
    // Remembered once committed: inside a framework transaction, a rollback can still undo the
    // rows this read saw or wrote, such as those of a rebuild or of the rows written above.
    let known = shared.current_scopes.clone();
    exec.after_commit(move || async move {
        known.remember(current);
        Ok(())
    })
    .await?;
    Ok(status)
}

/// `Ok` when the derived rows of `content_type` are current; else, after reading
/// `oxleaf_index_state` again, `QueryError::IndexStale` (TC-STORAGE-04). For the reads that
/// filter or order on an index key of the content type. No statement when this process already
/// found it current; otherwise the read of `status`, which is not counted.
pub(crate) async fn require_current(
    exec: &mut Exec<'_>,
    content_type: &str,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    if shared.current_scopes.contains(content_type) {
        return Ok(());
    }
    // Bookkeeping, not a statement of the query: not counted (see `Exec::uncounted`).
    let status = status(&mut exec.uncounted()).await?;
    if status
        .stale_content_types
        .iter()
        .any(|stale| stale == content_type)
    {
        return Err(StorageError::Query(QueryError::IndexStale {
            content_type: content_type.to_owned(),
        }));
    }
    Ok(())
}

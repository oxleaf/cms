//! `auth.prune` (docs/spec/editorial-access.md 11.9): the housekeeping job of the auth tables.
//!
//! It deletes the sessions that are no longer valid (11.3), the invitations whose `expires_at`
//! is more than 30 days ago, the password resets whose `expires_at` is more than 24 hours ago,
//! and the throttle rows whose window has ended (11.4). It writes no audit entry and reports no
//! executed job. The presence rows of 9.3 arrive with the slice that creates `oxleaf_presence`,
//! which adds them here.

use std::sync::Arc;

use async_trait::async_trait;
use laravel::time::{SignedDuration, Timestamp};

use super::session::{ABSOLUTE_LIFETIME, IDLE_TIMEOUT};
use super::throttle::{FORGOT, SIGN_IN};
use crate::editorial::{ExecutedJob, ScheduledJob};
use crate::storage::{Bind, Storage, StorageError};

/// How long after `expires_at` an invitation stays stored.
const INVITATION_KEPT: SignedDuration = SignedDuration::from_hours(30 * 24);

/// How long after `expires_at` a password reset stays stored.
const RESET_KEPT: SignedDuration = SignedDuration::from_hours(24);

/// The job `auth.prune`, over the app's storage.
pub(crate) struct AuthPrune {
    storage: Arc<dyn Storage>,
}

impl AuthPrune {
    pub(crate) fn new(storage: Arc<dyn Storage>) -> AuthPrune {
        AuthPrune { storage }
    }

    /// Deletes what is due at `now`, in one transaction; returns how many rows went.
    pub(crate) async fn prune(&self, now: Timestamp) -> Result<u64, StorageError> {
        let mut tx = self.storage.begin().await?;
        let mut exec = tx.framework();
        let b = exec.backend();
        let mut deleted = 0;

        // A session is valid while `now - last_active_at < 8 h`, `now - created_at < 7 d` and its
        // user is active (11.3).
        deleted += exec
            .execute(
                &format!(
                    "DELETE FROM oxleaf_sessions WHERE last_active_at <= {} OR created_at <= {} \
                     OR user_id IN (SELECT u.id FROM oxleaf_users u WHERE u.status <> 'active')",
                    b.time_param(1),
                    b.time_param(2),
                ),
                vec![
                    Bind::Time(Some(now - IDLE_TIMEOUT)),
                    Bind::Time(Some(now - ABSOLUTE_LIFETIME)),
                ],
            )
            .await?;
        deleted += exec
            .execute(
                &format!(
                    "DELETE FROM oxleaf_invitations WHERE expires_at < {}",
                    b.time_param(1)
                ),
                vec![Bind::Time(Some(now - INVITATION_KEPT))],
            )
            .await?;
        deleted += exec
            .execute(
                &format!(
                    "DELETE FROM oxleaf_password_resets WHERE expires_at < {}",
                    b.time_param(1)
                ),
                vec![Bind::Time(Some(now - RESET_KEPT))],
            )
            .await?;
        // A window ends at its start plus the window of its limit, which the key's prefix names
        // (`sign_in:` or `forgot:`).
        deleted += exec
            .execute(
                &format!(
                    "DELETE FROM oxleaf_throttles \
                     WHERE (\"key\" LIKE 'sign!_in:%' ESCAPE '!' AND window_started_at <= {}) \
                     OR (\"key\" LIKE 'forgot:%' ESCAPE '!' AND window_started_at <= {})",
                    b.time_param(1),
                    b.time_param(2),
                ),
                vec![
                    Bind::Time(Some(now - SIGN_IN.window)),
                    Bind::Time(Some(now - FORGOT.window)),
                ],
            )
            .await?;

        tx.commit().await?;
        Ok(deleted)
    }
}

#[async_trait]
impl ScheduledJob for AuthPrune {
    fn name(&self) -> &'static str {
        "auth.prune"
    }

    async fn run(&self, now: Timestamp) -> Vec<ExecutedJob> {
        // A housekeeping job reports no executed job; a failure is logged, and the next run tries
        // again.
        if let Err(error) = self.prune(now).await {
            laravel::report(laravel::Error::msg(format!(
                "oxleaf: the scheduled job auth.prune failed: {error}"
            )));
        }
        Vec::new()
    }
}

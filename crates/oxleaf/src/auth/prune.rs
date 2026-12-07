//! `auth.prune`: the housekeeping job of the auth tables.
//!
//! It deletes the sessions that are no longer valid, the invitations whose `expires_at` is more
//! than 30 days ago, the password resets whose `expires_at` is more than 24 hours ago, the
//! presence rows whose `last_seen_at` is more than 1 hour ago, and the throttle rows whose window
//! has ended. It writes no audit entry and reports no executed job.

use std::sync::Arc;

use async_trait::async_trait;
use laravel::model::Model;
use laravel::time::{SignedDuration, Timestamp};

use super::session::{ABSOLUTE_LIFETIME, IDLE_TIMEOUT};
use super::throttle::{FORGOT, SIGN_IN};
use super::{UserStatus, models};
use crate::editorial::{ExecutedJob, ScheduledJob};
use crate::storage::{Storage, StorageError, database_error};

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

    /// Deletes what is due at `now`, in one transaction; returns how many rows went. The deletes
    /// use the query builder inside the scope of that transaction: on the crate-private models of
    /// the auth tables, and on the presence store's table.
    pub(crate) async fn prune(&self, now: Timestamp) -> Result<u64, StorageError> {
        let now = crate::clock::truncate_to_millis(now);
        let mut tx = self.storage.begin().await?;
        let deleted = tx
            .scope(async |tx| -> Result<u64, StorageError> {
                let exec = tx.framework();
                let mut deleted = 0;

                // A session is valid while `now - last_active_at < 8 h`, `now - created_at < 7 d`
                // and its user is active.
                let inactive = exec
                    .table(models::User::META.table)?
                    .select(["id"])
                    .filter(models::User::status.ne(UserStatus::Active.as_str()));
                deleted += exec
                    .table(models::Session::META.table)?
                    .filter(
                        models::Session::last_active_at.le(now - IDLE_TIMEOUT)
                            | models::Session::created_at.le(now - ABSOLUTE_LIFETIME)
                            | models::Session::user_id.is_in(inactive),
                    )
                    .delete()
                    .await
                    .map_err(database_error)?;
                deleted += exec
                    .table(models::Invitation::META.table)?
                    .filter(models::Invitation::expires_at.lt(now - INVITATION_KEPT))
                    .delete()
                    .await
                    .map_err(database_error)?;
                deleted += exec
                    .table(models::PasswordReset::META.table)?
                    .filter(models::PasswordReset::expires_at.lt(now - RESET_KEPT))
                    .delete()
                    .await
                    .map_err(database_error)?;
                deleted += crate::editorial::presence::prune(&exec, now).await?;
                // A window ends at its start plus the window of its limit, which the key's prefix
                // names (`sign_in:` or `forgot:`). A prefix is the half-open range of keys up to
                // the same text ending in `;`, the character after `:`: a plain comparison that
                // matches the same keys on both databases, where the builder's `starts_with` is a
                // case-insensitive `like`.
                let key = models::Throttle::throttle_key;
                deleted += exec
                    .table(models::Throttle::META.table)?
                    .filter(
                        (key.ge("sign_in:")
                            & key.lt("sign_in;")
                            & models::Throttle::window_started_at.le(now - SIGN_IN.window))
                            | (key.ge("forgot:")
                                & key.lt("forgot;")
                                & models::Throttle::window_started_at.le(now - FORGOT.window)),
                    )
                    .delete()
                    .await
                    .map_err(database_error)?;
                Ok(deleted)
            })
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

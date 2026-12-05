//! The dispatcher (docs/spec/actions.md 3.3, 3.4): the one path every write takes.

use std::any::TypeId;
use std::str::FromStr;
use std::sync::Arc;

use serde_json::Value;

use super::runtime::{actor_ref, conceal, user_only};
use super::{
    Action, ActionCx, ActionRegistry, ContentEvent, Emitter, Error, ErrorData, ErrorKind,
    Principal, Runtime, WriteLog, WriteLogEntry,
};
use crate::audit::{AuditCode, NewAuditEntry, TargetKind};
use crate::auth::{ChangePassword, with_loaded_token};
use crate::id::{AssetId, LeafId};
use crate::storage::{StorageError, Tx};

/// Runs actions: a singleton of the app's container (`resolve::<Dispatcher>()`).
///
/// One dispatch runs the steps of 3.4 in order: look up and decode (the dynamic path only), the
/// user-only check, one transaction with one reading of the clock, authorize, validate, execute,
/// one audit entry in the same transaction, commit, and after the commit the events and the write
/// log entry. A failed step ends the dispatch with its error and rolls everything back; so does
/// dropping the dispatch's future before the commit. Once the commit has started, the events and
/// the write log entry follow even when the caller is gone. The one write outside the
/// transaction is the attempt `ChangePassword` counts between the user-only check and the
/// transaction (3.4 "Atomicity"; editorial-access.md 11.7).
pub struct Dispatcher {
    registry: Arc<ActionRegistry>,
    runtime: Arc<Runtime>,
    emitter: Arc<Emitter>,
    write_log: Arc<WriteLog>,
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher").finish_non_exhaustive()
    }
}

/// The app's dispatcher over its action registry and runtime (3.3), with the emitter of its
/// events and its write log.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
#[laravel::container::singleton]
async fn dispatcher(
    registry: Arc<ActionRegistry>,
    runtime: Arc<Runtime>,
    emitter: Arc<Emitter>,
    write_log: Arc<WriteLog>,
) -> laravel::Result<Dispatcher> {
    Ok(Dispatcher::new(registry, runtime, emitter, write_log))
}

impl Dispatcher {
    pub(crate) fn new(
        registry: Arc<ActionRegistry>,
        runtime: Arc<Runtime>,
        emitter: Arc<Emitter>,
        write_log: Arc<WriteLog>,
    ) -> Dispatcher {
        Dispatcher {
            registry,
            runtime,
            emitter,
            write_log,
        }
    }

    /// The app's permission evaluation: what the MCP server computes a principal's tool set
    /// with (actions.md 12.5).
    #[cfg_attr(
        not(feature = "mcp"),
        allow(dead_code, reason = "only the MCP server asks for it")
    )]
    pub(crate) fn access(&self) -> &crate::auth::Access {
        &self.runtime.access
    }

    /// The typed path: Rust callers and tests. It starts at step 3.
    ///
    /// # Errors
    ///
    /// `Unauthenticated` for a principal whose user (or token owner) is not active, then the
    /// errors of 3.4 in the order of 4.4. An `internal` error carries the message
    /// `Internal error.`; its cause is logged.
    pub async fn dispatch<A: Action>(
        &self,
        principal: &Principal,
        action: A,
    ) -> Result<A::Output, Error> {
        let outcome = async {
            let token = self.runtime.authenticate(principal).await?;
            with_loaded_token(token, self.pipeline(principal, action, true)).await
        };
        outcome.await.map_err(conceal)
    }

    /// The dynamic path: every adapter (the admin's transport, the generated CLI commands, the
    /// MCP server). It decodes `input` into the action's struct (step 2), then runs as
    /// [`dispatch`](Self::dispatch).
    ///
    /// # Errors
    ///
    /// `Unauthenticated` first; `NotFound` with `resource: "action"` for a wire name that is not
    /// in the registry; `InvalidInput` when the input does not decode (5.2); then as
    /// [`dispatch`](Self::dispatch).
    pub async fn dispatch_json(
        &self,
        principal: &Principal,
        wire_name: &str,
        input: Value,
    ) -> Result<Value, Error> {
        let outcome = async {
            let token = self.runtime.authenticate(principal).await?;
            let entry = self
                .registry
                .get(wire_name)
                .ok_or_else(|| Error::not_found("action", wire_name))?;
            with_loaded_token(token, entry.run(self, principal, input)).await
        };
        outcome.await.map_err(conceal)
    }

    /// The path of the system operations (actions.md 7): only `SchedulerRunner` calls it, with a
    /// principal of the source `scheduler`. It runs the pipeline from step 4: no user-only check,
    /// and the principal is not authenticated again (2.3 rule 4).
    ///
    /// # Errors
    ///
    /// The errors of steps 5 to 9.
    #[allow(
        dead_code,
        reason = "the system operations of later slices (S-16, S-23) run through it"
    )]
    pub(crate) async fn dispatch_system<A: Action>(
        &self,
        principal: &Principal,
        action: A,
    ) -> Result<A::Output, Error> {
        self.pipeline(principal, action, false)
            .await
            .map_err(conceal)
    }

    /// Steps 3 to 11; step 3 only when `check_user_only`.
    pub(crate) async fn pipeline<A: Action>(
        &self,
        principal: &Principal,
        action: A,
        check_user_only: bool,
    ) -> Result<A::Output, Error> {
        // Step 3: the user-only check.
        if check_user_only {
            user_only(A::META.user_only, A::META.wire_name, principal)?;
        }
        // Step 4: one reading of the clock, one transaction.
        let now = self.runtime.clock.now();
        if TypeId::of::<A>() == TypeId::of::<ChangePassword>() {
            // Before the transaction: on SQLite it holds the write lock, and the count commits
            // whatever the action answers.
            crate::auth::count_change_attempt(
                principal,
                &*self.runtime.storage,
                &self.runtime.reader,
                now,
            )
            .await?;
        }
        let tx = self.runtime.storage.begin().await.map_err(storage)?;
        let mut cx = ActionCx::new(principal, now, &self.runtime, tx);
        // Steps 5 to 7. Dropping `cx` on an error drops the transaction, which rolls back.
        let outcome = steps(action, &mut cx).await?;
        let mut tx = cx.into_tx();
        if !outcome.changed {
            // No change (TC-ACTIONS-01): nothing is audited, emitted or recorded.
            if let Err(error) = tx.rollback().await {
                report_storage("rolling back a no-op", &error);
            }
            return Ok(outcome.output);
        }
        let draft = outcome.audit;
        let entry = WriteLogEntry {
            action: A::META.name,
            actor: *principal.actor(),
            source: principal.source(),
            leaf: draft
                .target
                .as_ref()
                .filter(|target| target.kind == TargetKind::Leaf)
                .and_then(|target| target.id)
                .and_then(|id| LeafId::from_uuid(id).ok()),
            asset: draft
                .target
                .as_ref()
                .filter(|target| target.kind == TargetKind::Asset)
                .and_then(|target| target.id)
                .and_then(|id| AssetId::from_uuid(id).ok()),
            site: draft.site.clone(),
            at: now,
        };
        // Step 8: the audit entry, in the same transaction, with the actor's current names.
        if outcome.audit_entry {
            let code = AuditCode::from_str(A::META.audit_code).map_err(|error| {
                Error::new(ErrorKind::Internal, error.to_string(), ErrorData::None)
            })?;
            let actor = actor_ref(&mut tx, *principal.actor()).await?;
            self.runtime
                .audit
                .append(
                    &mut tx,
                    NewAuditEntry {
                        at: now,
                        actor,
                        source: principal.source(),
                        code,
                        action: A::META.name.to_owned(),
                        target: draft.target,
                        site: draft.site,
                        site_group: draft.site_group,
                        details: draft.details,
                    },
                )
                .await?;
        }
        // Steps 9 and 10, then step 11.
        self.commit_and_emit(tx, outcome.events, entry).await?;
        Ok(outcome.output)
    }

    /// Step 9, the commit, and step 10 after it: the events, then the write log entry. Both run
    /// in a task of their own, so they finish even when the caller drops the dispatch's future
    /// while they run (3.4 "Cancellation"); the task runs in the caller's app context, where the
    /// framework's event bus lives.
    async fn commit_and_emit(
        &self,
        tx: Tx,
        events: Vec<Box<dyn ContentEvent>>,
        entry: WriteLogEntry,
    ) -> Result<(), Error> {
        let emitter = Arc::clone(&self.emitter);
        let write_log = Arc::clone(&self.write_log);
        let work = async move {
            commit(tx).await?;
            emitter.emit(events).await;
            write_log.record(entry);
            Ok::<(), Error>(())
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return work.await;
        };
        let task = match laravel::context::Context::current() {
            Some(context) => runtime.spawn(context.scope(work)),
            None => runtime.spawn(work),
        };
        task.await.unwrap_or_else(|error| {
            laravel::report(laravel::Error::msg(format!(
                "oxleaf: the commit of a dispatch did not finish: {error}"
            )));
            Err(Error::internal())
        })
    }
}

/// Steps 5 to 7: authorize, validate, execute.
async fn steps<A: Action>(
    action: A,
    cx: &mut ActionCx<'_>,
) -> Result<super::Outcome<A::Output>, Error> {
    action.authorize(cx).await?;
    action.validate(cx).await?;
    action.execute(cx).await
}

/// Step 9: a failed commit is `Unavailable` when the database did not answer in time, else
/// `Internal`, whose cause is logged.
async fn commit(tx: Tx) -> Result<(), Error> {
    tx.commit().await.map_err(|error| match error {
        StorageError::Busy => Error::new(
            ErrorKind::Unavailable,
            "The database did not answer in time; nothing was changed.",
            ErrorData::None,
        ),
        other => {
            report_storage("committing a dispatch", &other);
            Error::internal()
        }
    })
}

/// A storage error of the dispatcher's own steps: its cause is logged when it is `Internal`.
fn storage(error: StorageError) -> Error {
    if matches!(error, StorageError::Database { .. }) {
        report_storage("opening a dispatch's transaction", &error);
        return Error::internal();
    }
    Error::from(error)
}

fn report_storage(doing: &str, error: &StorageError) {
    laravel::report(laravel::Error::msg(format!("oxleaf: {doing}: {error}")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{ReadRegistry, WriteLog};

    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn the_registries_and_the_dispatcher_are_send_and_sync() {
        // actions.md 3.3: resolvable from the container on any task.
        assert_send_sync::<Dispatcher>();
        assert_send_sync::<ActionRegistry>();
        assert_send_sync::<ReadRegistry>();
        assert_send_sync::<WriteLog>();
    }
}

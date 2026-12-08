//! The dispatcher: the one path every write takes.

use std::any::TypeId;
use std::str::FromStr;
use std::sync::Arc;

use laravel::time::Timestamp;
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
/// One dispatch runs these steps in order:
///
/// 1. look up the action by its wire name (the dynamic path only);
/// 2. decode the JSON input (the dynamic path only);
/// 3. the user-only check;
/// 4. begin one transaction and read the clock once; inside a caller's framework transaction the
///    transaction is a savepoint of it;
/// 5. authorize;
/// 6. validate;
/// 7. execute;
/// 8. append one audit entry, inside the transaction's scope like steps 5 to 7;
/// 9. commit;
/// 10. after the outermost commit, emit the events and record the write log entry, as after-commit
///     work of the transaction;
/// 11. return the output.
///
/// A failed step ends the dispatch with its error and rolls everything back; so does dropping the
/// dispatch's future before the commit. The whole dispatch runs in the calling task. The one write
/// outside the transaction is the attempt `ChangePassword` counts on a connection of its own before
/// anything else is read.
pub struct Dispatcher {
    registry: Arc<ActionRegistry>,
    runtime: Arc<Runtime>,
    emitter: Arc<Emitter>,
    write_log: Arc<WriteLog>,
    /// The dispatches of this app between step 4 and the end of step 9: what the kit's contract
    /// check reads (`TestApp::assert_writes_in_actions`).
    #[cfg(feature = "testing")]
    in_flight: Arc<std::sync::atomic::AtomicUsize>,
}

/// One dispatch in flight: counted from step 4 until it is dropped, on every exit path (an error, a
/// rollback, a dropped future, the end of step 9).
#[cfg(feature = "testing")]
struct InFlight(Arc<std::sync::atomic::AtomicUsize>);

#[cfg(feature = "testing")]
impl InFlight {
    fn enter(count: &Arc<std::sync::atomic::AtomicUsize>) -> InFlight {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        InFlight(Arc::clone(count))
    }
}

#[cfg(feature = "testing")]
impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher").finish_non_exhaustive()
    }
}

/// The app's dispatcher over its action registry and runtime, with the emitter of its events and
/// its write log.
#[laravel::container::singleton]
async fn dispatcher(
    registry: Arc<ActionRegistry>,
    runtime: Arc<Runtime>,
    emitter: Arc<Emitter>,
    write_log: Arc<WriteLog>,
) -> laravel::Result<Dispatcher> {
    Ok(Dispatcher::new(registry, runtime, emitter, write_log))
}

/// What a dispatch of a typed or dynamic path did before it authenticated the principal: its one
/// reading of the clock, and the attempt `ChangePassword` counted, whose result the pipeline
/// returns after the user-only check.
pub(crate) struct Prelude {
    now: Timestamp,
    attempt: Result<(), Error>,
}

/// What steps 5 to 8 leave for the commit.
enum Done<O> {
    /// No change: nothing is audited, emitted or recorded.
    Unchanged(O),
    Changed {
        output: O,
        events: Vec<Box<dyn ContentEvent>>,
        entry: WriteLogEntry,
    },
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
            #[cfg(feature = "testing")]
            in_flight: Arc::default(),
        }
    }

    /// The number of this app's dispatches between step 4 and the end of step 9, shared with the
    /// kit's contract check.
    #[cfg(feature = "testing")]
    pub(crate) fn in_flight(&self) -> Arc<std::sync::atomic::AtomicUsize> {
        Arc::clone(&self.in_flight)
    }

    /// The app's permission evaluation: what the MCP server computes a principal's tool set with.
    #[cfg_attr(
        not(feature = "mcp"),
        allow(dead_code, reason = "only the MCP server asks for it")
    )]
    pub(crate) fn access(&self) -> &crate::auth::Access {
        &self.runtime.access
    }

    /// Reads on the app's default connection outside any transaction: what the scheduler selects
    /// the due items with before it dispatches each in a transaction of its own.
    pub(crate) fn reader(&self) -> &crate::storage::Reader {
        &self.runtime.reader
    }

    /// The typed path: Rust callers and tests. It starts at step 3.
    ///
    /// # Errors
    ///
    /// `Unauthenticated` for a principal whose user (or token owner) is not active, then the errors
    /// of steps 3 to 9, the first that applies: `PermissionDenied` for a user-only action,
    /// `NotFound` for a missing target, `PermissionDenied`, `Trashed`, the `Conflict` of a leaf
    /// that is not enabled, `StaleVersion`, `InvalidInput`, `ValidationFailed`, then the errors of
    /// the execution and the commit. An `internal` error carries the message `Internal error.`; its
    /// cause is logged.
    pub async fn dispatch<A: Action>(
        &self,
        principal: &Principal,
        action: A,
    ) -> Result<A::Output, Error> {
        let outcome = async {
            let counts = TypeId::of::<A>() == TypeId::of::<ChangePassword>();
            let prelude = self.prelude(counts, principal).await;
            let token = self.runtime.authenticate(principal).await?;
            let pipeline = Box::pin(self.pipeline(principal, action, Some(prelude)));
            with_loaded_token(token, pipeline).await
        };
        outcome.await.map_err(conceal)
    }

    /// The dynamic path: every adapter (the admin's transport, the generated CLI commands, the
    /// MCP server). It decodes `input` into the action's struct (step 2), then runs as
    /// [`dispatch`](Self::dispatch).
    ///
    /// # Errors
    ///
    /// `Unauthenticated` first; `NotFound` with `resource: "action"` for a wire name that is not in
    /// the registry; `InvalidInput` when the input does not decode; then as
    /// [`dispatch`](Self::dispatch).
    pub async fn dispatch_json(
        &self,
        principal: &Principal,
        wire_name: &str,
        input: Value,
    ) -> Result<Value, Error> {
        let outcome = async {
            // Wire names are unique in the registry, and `ChangePassword` is always in it.
            let counts = wire_name == ChangePassword::META.wire_name;
            let prelude = self.prelude(counts, principal).await;
            let token = self.runtime.authenticate(principal).await?;
            let entry = self
                .registry
                .get(wire_name)
                .ok_or_else(|| Error::not_found("action", wire_name))?;
            with_loaded_token(token, entry.run(self, principal, input, prelude)).await
        };
        outcome.await.map_err(conceal)
    }

    /// The path of the system operations: only `SchedulerRunner` calls it, with a principal of the
    /// source `scheduler`. It runs the pipeline from step 4: no user-only check, and the principal
    /// is not authenticated again. As on every path, a `ChangePassword` attempt is counted first.
    ///
    /// # Errors
    ///
    /// `RateLimited` or `Unavailable` of a counted attempt, then the errors of steps 5 to 9.
    pub(crate) async fn dispatch_system<A: Action>(
        &self,
        principal: &Principal,
        action: A,
    ) -> Result<A::Output, Error> {
        self.pipeline(principal, action, None)
            .await
            .map_err(conceal)
    }

    /// The dispatch's one reading of the clock and, for `ChangePassword`, its counted attempt. The
    /// count runs first, on the throttle's own connection: on SQLite a write beside a caller's
    /// transaction that has read or written cannot commit, and the dispatch's own reads join that
    /// transaction.
    async fn prelude(&self, counts: bool, principal: &Principal) -> Prelude {
        let now = self.runtime.clock.now();
        let attempt = if counts {
            crate::auth::count_change_attempt(principal, &self.runtime.reader, now).await
        } else {
            Ok(())
        };
        Prelude { now, attempt }
    }

    /// Steps 3 to 11; step 3 only with a `prelude` (the typed and dynamic paths). Without one (the
    /// system path) the pipeline reads the clock and counts the attempt of `ChangePassword` itself,
    /// so every path counts it.
    pub(crate) async fn pipeline<A: Action>(
        &self,
        principal: &Principal,
        action: A,
        prelude: Option<Prelude>,
    ) -> Result<A::Output, Error> {
        let Prelude { now, attempt } = match prelude {
            Some(prelude) => {
                // Step 3: the user-only check and an extension's scope; the counted attempt's
                // answer follows them.
                let namespace = self
                    .registry
                    .by_name(A::META.name)
                    .and_then(|entry| entry.namespace);
                user_only(A::META.user_only, A::META.wire_name, namespace, principal)?;
                prelude
            }
            None => {
                let counts = TypeId::of::<A>() == TypeId::of::<ChangePassword>();
                self.prelude(counts, principal).await
            }
        };
        attempt?;
        // Steps 4 to 9 count as in flight for the kit's contract check.
        #[cfg(feature = "testing")]
        let _in_flight = InFlight::enter(&self.in_flight);
        // Step 4: one transaction, a savepoint inside a caller's transaction.
        let mut tx = self.runtime.storage.begin().await.map_err(storage)?;
        // Steps 5 to 8 inside the transaction's scope. Dropping `tx` on an error rolls it back.
        // The steps are boxed: the framework's scope nests them in futures of its own.
        let done = tx
            .scope(async |tx| Box::pin(self.steps(principal, now, action, tx)).await)
            .await?;
        let (output, events, entry) = match done {
            Done::Unchanged(output) => {
                if let Err(error) = tx.rollback().await {
                    report_storage("rolling back a no-op", &error);
                }
                return Ok(output);
            }
            Done::Changed {
                output,
                events,
                entry,
            } => (output, events, entry),
        };
        // Step 10, registered before step 9: the framework runs it after the outermost commit, in
        // this context, and discards it on a rollback. It never fails.
        let emitter = Arc::clone(&self.emitter);
        let write_log = Arc::clone(&self.write_log);
        tx.after_commit(move || async move {
            emitter.emit(events).await;
            write_log.record(entry);
            Ok(())
        })
        .await
        .map_err(|error| {
            report_storage("registering a dispatch's after-commit work", &error);
            Error::internal()
        })?;
        commit(tx).await?;
        Ok(output)
    }

    /// Steps 5 to 8: authorize, validate, execute, and the audit entry in the same transaction,
    /// with the actor's current names.
    async fn steps<A: Action>(
        &self,
        principal: &Principal,
        now: Timestamp,
        action: A,
        tx: &mut Tx,
    ) -> Result<Done<A::Output>, Error> {
        let mut cx = ActionCx::new(principal, now, &self.runtime, tx);
        action.authorize(&mut cx).await?;
        action.validate(&mut cx).await?;
        let outcome = action.execute(&mut cx).await?;
        if !outcome.changed {
            return Ok(Done::Unchanged(outcome.output));
        }
        let draft = outcome.audit;
        // An extension's target kind must be one a registered extension declares; anything else is
        // a defect of the action, and the dispatch rolls back.
        if let Some(target) = &draft.target
            && matches!(target.kind, TargetKind::Extension(_))
            && !self.runtime.extensions.knows_target_kind(&target.kind)
        {
            return Err(Error::new(
                ErrorKind::Internal,
                format!(
                    "{} named the audit target kind {}, which no registered extension declares",
                    A::META.name,
                    target.kind.as_str()
                ),
                ErrorData::None,
            ));
        }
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
        if outcome.audit_entry {
            let code = cx.audit_code().unwrap_or(A::META.audit_code);
            let code = AuditCode::from_str(code).map_err(|error| {
                Error::new(ErrorKind::Internal, error.to_string(), ErrorData::None)
            })?;
            let tx = cx.tx();
            let actor = actor_ref(tx, *principal.actor()).await?;
            self.runtime
                .audit
                .append(
                    tx,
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
        Ok(Done::Changed {
            output: outcome.output,
            events: outcome.events,
            entry,
        })
    }
}

/// Step 9: a failed commit is `Unavailable` when the database did not answer in time, else
/// `Internal`, whose cause is logged. After-commit work of another package that failed after the
/// commit is reported by the commit, which then succeeds.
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
        // Resolvable from the container on any task.
        assert_send_sync::<Dispatcher>();
        assert_send_sync::<ActionRegistry>();
        assert_send_sync::<ReadRegistry>();
        assert_send_sync::<WriteLog>();
    }

    /// The system path counts a `ChangePassword` attempt as the typed and dynamic paths do, so the
    /// lockout does not depend on the entry point.
    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn the_system_path_counts_a_change_password_attempt() {
        use crate::testing::{Fixture, TestApp, fixture_id};

        let app = TestApp::fixture(Fixture::Ux).await;
        let eddie = crate::id::UserId::from_uuid(fixture_id("user.eddie")).expect("never nil");
        let principal = Principal::scheduler(crate::action::Actor::User { user: eddie });
        let dispatcher = app.resolve::<Dispatcher>();
        let mut kinds = Vec::new();

        for _ in 0..6 {
            let attempt = ChangePassword {
                current_password: "not-the-fixture-password".into(),
                new_password: "new-password-1".into(),
            };
            let error = app
                .scope(async || dispatcher.dispatch_system(&principal, attempt).await)
                .await
                .expect_err("a wrong current password");
            kinds.push(error.kind);
        }

        assert_eq!(
            kinds,
            [
                ErrorKind::ValidationFailed,
                ErrorKind::ValidationFailed,
                ErrorKind::ValidationFailed,
                ErrorKind::ValidationFailed,
                ErrorKind::ValidationFailed,
                ErrorKind::RateLimited,
            ]
        );
    }
}

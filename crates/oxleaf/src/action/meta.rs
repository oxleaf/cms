//! The `Action` trait and what an action hands the dispatcher (docs/spec/actions.md 3.1).

use std::future::Future;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Error, Event, Principal, Runtime};
use crate::action::registry::BoxFuture;
use crate::audit::AuditTargetDraft;
use crate::auth::{Access, Capability, CurrentUser, LeafAction};
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;
use crate::storage::Tx;

/// A write: one Rust struct that is the action's input (D-ACT-01). The dispatcher runs it through
/// the pipeline of 3.4: authorize, validate, execute in one transaction, audit, emit.
///
/// The three steps are written as `async fn` in an implementation; their futures must be `Send`,
/// so the dispatcher can run on any task of the app.
pub trait Action: Sized + Send + Sync + 'static + DeserializeOwned + schemars::JsonSchema {
    type Output: Serialize + schemars::JsonSchema + Send;
    const META: ActionMeta;

    /// May this principal do this, on this target? Reads state through `cx`; writes nothing.
    fn authorize(&self, cx: &mut ActionCx<'_>) -> impl Future<Output = Result<(), Error>> + Send;
    /// Is the input valid for the current state and the schema description? Writes nothing.
    fn validate(&self, cx: &mut ActionCx<'_>) -> impl Future<Output = Result<(), Error>> + Send;
    /// Performs the write through `cx.tx()` and describes what happened.
    fn execute(
        self,
        cx: &mut ActionCx<'_>,
    ) -> impl Future<Output = Result<Outcome<Self::Output>, Error>> + Send;
}

/// What the registry, the transports and the audit log know of an action (3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionMeta {
    /// `"UpdateLeaf"`: the struct name, `<Verb><Resource>`; recorded in audit entries and the
    /// write log.
    pub name: &'static str,
    /// `"leaf_update"`: the resource in snake case, `_`, the verb in lower case. The MCP tool name
    /// and the name in the JSON transports.
    pub wire_name: &'static str,
    /// `"updated"`: one of the audit codes of editorial-access.md 14.2.
    pub audit_code: &'static str,
    /// `"LeafUpdated"`: the action's own event.
    pub event: &'static str,
    /// `"Update a leaf"`: shown by `--help` and as the MCP tool title.
    pub title: &'static str,
    /// One to three English sentences for agents and `--help`.
    pub description: &'static str,
    /// Any one of these, somewhere: used only to list tools and commands (12.5).
    pub needs: &'static [Permission],
    /// `true`: rejected for every `Actor::Token` (2.3 rule 2).
    pub user_only: bool,
    /// Has a generated CLI command.
    pub cli: bool,
    /// Has a generated MCP tool.
    pub mcp: bool,
    /// The MCP annotation `destructiveHint`.
    pub destructive: bool,
}

/// A permission an action or read needs to be listed (3.1, 8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    /// A leaf action (`oxleaf::auth::LeafAction`).
    Leaf(LeafAction),
    /// A capability (`oxleaf::auth::Capability`).
    Capability(Capability),
    /// The principal's own account or tokens: every user actor has it.
    SelfService,
}

/// What an action sees while it runs (3.1): the principal, the dispatch's now (read once from the
/// app clock), the schema description, the sites, permission evaluation and the action's one
/// transaction.
pub struct ActionCx<'a> {
    principal: &'a Principal,
    now: DateTime<Utc>,
    runtime: &'a Runtime,
    tx: Tx,
    /// The signed-in session the transport ran the dispatch in, if any.
    session: Option<CurrentUser>,
    /// The writes that commit even when the dispatch fails (see [`KeptWrite`]).
    kept: Vec<Box<dyn KeptWrite>>,
}

/// A write that an action asks to keep even when its dispatch fails: the throttle hit of a wrong
/// current password in `ChangePassword` (editorial-access.md 11.4, 11.7), which counts although
/// the action answers `ValidationFailed` and stores nothing else.
///
/// When steps 5 to 7 of the pipeline fail after an action kept a write, the dispatcher rolls the
/// action's transaction back first, then runs every kept write in one transaction of its own at
/// the dispatch's now, commits it, and returns the action's error. Nothing is audited, emitted or
/// recorded for it. A dispatch that succeeds drops its kept writes: the action writes what it
/// needs through its own transaction.
pub(crate) trait KeptWrite: Send + Sync {
    /// Performs the write through `tx`.
    fn run<'t>(
        self: Box<Self>,
        tx: &'t mut Tx,
        now: DateTime<Utc>,
    ) -> BoxFuture<'t, Result<(), Error>>;
}

impl std::fmt::Debug for ActionCx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActionCx")
            .field("principal", &self.principal)
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

impl<'a> ActionCx<'a> {
    pub(crate) fn new(
        principal: &'a Principal,
        now: DateTime<Utc>,
        runtime: &'a Runtime,
        tx: Tx,
    ) -> ActionCx<'a> {
        ActionCx {
            principal,
            now,
            runtime,
            tx,
            session: crate::auth::session::signed_in(),
            kept: Vec::new(),
        }
    }

    /// Takes the writes that the action asked to keep on failure.
    pub(crate) fn take_kept(&mut self) -> Vec<Box<dyn KeptWrite>> {
        std::mem::take(&mut self.kept)
    }

    /// The transaction, handed back to the dispatcher after `execute`.
    pub(crate) fn into_tx(self) -> Tx {
        self.tx
    }
}

impl ActionCx<'_> {
    /// Who runs the action.
    #[must_use]
    pub fn principal(&self) -> &Principal {
        self.principal
    }

    /// The dispatch's now: read once from `oxleaf::clock::Clock`; every timestamp the action
    /// writes is this value.
    #[must_use]
    pub fn now(&self) -> DateTime<Utc> {
        self.now
    }

    /// The schema description.
    #[must_use]
    pub fn schema(&self) -> &SchemaDescription {
        &self.runtime.schema
    }

    /// The sites and site groups.
    #[must_use]
    pub fn sites(&self) -> &SiteRegistry {
        &self.runtime.sites
    }

    /// Permission evaluation.
    #[must_use]
    pub fn access(&self) -> &Access {
        &self.runtime.access
    }

    /// The action's one transaction (`oxleaf::storage::Tx`).
    pub fn tx(&mut self) -> &mut Tx {
        &mut self.tx
    }

    /// The session of the request the dispatch runs for: the context that the transport set
    /// after `oxleaf::auth::authenticate` resolved it. `ChangePassword` keeps it
    /// (editorial-access.md 11.7). `None` outside such a context.
    pub(crate) fn session(&self) -> Option<CurrentUser> {
        self.session
    }

    /// Keeps a write even when the dispatch fails (see [`KeptWrite`]).
    pub(crate) fn keep_on_failure(&mut self, write: Box<dyn KeptWrite>) {
        self.kept.push(write);
    }
}

/// What `execute` returns (3.1).
pub struct Outcome<O> {
    pub output: O,
    /// `false`: the action wrote nothing (3.4 step 7); the dispatcher rolls back and records
    /// nothing.
    pub changed: bool,
    pub audit: AuditDraft,
    /// `false` only for a coalescing autosave (editorial-access.md 7.3): no audit entry is
    /// appended.
    pub audit_entry: bool,
    /// In emission order; the first is the action's own event (section 9).
    pub events: Vec<Box<dyn Event>>,
}

impl<O> Outcome<O> {
    /// A change with its audit draft and its events.
    pub fn changed(output: O, audit: AuditDraft, events: Vec<Box<dyn Event>>) -> Outcome<O> {
        Outcome {
            output,
            changed: true,
            audit,
            audit_entry: true,
            events,
        }
    }

    /// A no-op (TC-ACTIONS-01): nothing is written, audited, emitted or recorded.
    pub fn unchanged(output: O) -> Outcome<O> {
        Outcome {
            output,
            changed: false,
            audit: AuditDraft::default(),
            audit_entry: false,
            events: Vec::new(),
        }
    }
}

impl<O: std::fmt::Debug> std::fmt::Debug for Outcome<O> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outcome")
            .field("output", &self.output)
            .field("changed", &self.changed)
            .field("audit", &self.audit)
            .field("audit_entry", &self.audit_entry)
            .field(
                "events",
                &self
                    .events
                    .iter()
                    .map(|event| event.name())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

/// What the audit entry of a change says beside what the dispatcher knows (3.1, 6.10). The
/// dispatcher turns it into the `oxleaf::audit::NewAuditEntry` of editorial-access.md 14.2.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditDraft {
    /// `None` only for `EmptyTrash`.
    pub target: Option<AuditTargetDraft>,
    /// A site handle; `None` for group-wide and install-wide changes.
    pub site: Option<String>,
    /// Set for a leaf target (also when `site` is set); `None` otherwise.
    pub site_group: Option<String>,
    /// A JSON object; the semantics owner defines its keys (6.10).
    pub details: Value,
}

/// No target, no site, `details` `{}`.
impl Default for AuditDraft {
    fn default() -> AuditDraft {
        AuditDraft {
            target: None,
            site: None,
            site_group: None,
            details: Value::Object(serde_json::Map::new()),
        }
    }
}

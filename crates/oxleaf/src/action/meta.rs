//! The `Action` trait and what an action hands the dispatcher.

use std::any::Any;
use std::future::Future;

use laravel::time::Timestamp;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{ContentEvent, Error, Principal, Runtime};
use crate::audit::AuditTargetDraft;
use crate::auth::{Access, Capability, CurrentUser, LeafAction};
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;
use crate::storage::Tx;

/// A write: one Rust struct that is the action's input. The dispatcher runs it through the
/// pipeline: authorize, validate, execute in one transaction, audit, emit.
///
/// The three steps are written as `async fn` in an implementation; their futures must be `Send`,
/// so the dispatcher can run on any task of the app.
pub trait Action: Sized + Send + Sync + 'static + DeserializeOwned + schemars::JsonSchema {
    /// What a successful dispatch returns to the caller, in its JSON form on the transports.
    type Output: Serialize + schemars::JsonSchema + Send;
    /// What the registry, the transports and the audit log know of the action.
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

/// What the registry, the transports and the audit log know of an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionMeta {
    /// `"UpdateLeaf"`: the struct name, `<Verb><Resource>`; recorded in audit entries and the
    /// write log.
    pub name: &'static str,
    /// `"leaf_update"`: the resource in snake case, `_`, the verb in lower case. The MCP tool name
    /// and the name in the JSON transports.
    pub wire_name: &'static str,
    /// `"updated"`: one of the audit codes of [`AuditCode`](crate::audit::AuditCode).
    pub audit_code: &'static str,
    /// `"LeafUpdated"`: the action's own event.
    pub event: &'static str,
    /// `"Update a leaf"`: shown by `--help` and as the MCP tool title.
    pub title: &'static str,
    /// One to three English sentences for agents and `--help`.
    pub description: &'static str,
    /// Any one of these, somewhere: used only to list tools and commands.
    pub needs: &'static [Permission],
    /// `true`: rejected for every `Actor::Token`.
    pub user_only: bool,
    /// Has a generated CLI command.
    pub cli: bool,
    /// Has a generated MCP tool.
    pub mcp: bool,
    /// The MCP annotation `destructiveHint`.
    pub destructive: bool,
}

/// A permission an action or read needs to be listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    /// A leaf action (`oxleaf::auth::LeafAction`).
    Leaf(LeafAction),
    /// A capability (`oxleaf::auth::Capability`).
    Capability(Capability),
    /// The principal's own account or tokens: every user actor has it.
    SelfService,
}

/// What an action sees while it runs: the principal, the dispatch's now (read once from the app
/// clock), the schema description, the sites, permission evaluation and the action's one
/// transaction.
pub struct ActionCx<'a> {
    principal: &'a Principal,
    now: Timestamp,
    runtime: &'a Runtime,
    tx: &'a mut Tx,
    /// The signed-in session the transport ran the dispatch in, if any.
    session: Option<CurrentUser>,
    /// What one step of the action handed the next one (`carry`).
    carried: Option<Box<dyn Any + Send + Sync>>,
    /// The audit code of this dispatch's entry when it is not `META.audit_code` (`audit_as`).
    audit_code: Option<&'static str>,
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
        now: Timestamp,
        runtime: &'a Runtime,
        tx: &'a mut Tx,
    ) -> ActionCx<'a> {
        ActionCx {
            principal,
            now,
            runtime,
            tx,
            session: crate::auth::session::signed_in(),
            carried: None,
            audit_code: None,
        }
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
    pub fn now(&self) -> Timestamp {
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

    /// The action's one transaction (`oxleaf::storage::Tx`). Its reads answer for every leaf and
    /// site, without a permission check: an action checks a leaf it names with
    /// [`access`](Self::access).
    pub fn tx(&mut self) -> &mut Tx {
        self.tx
    }

    /// The transaction together with what a step reads beside it: permission evaluation, the
    /// principal and the sites, borrowed at once.
    pub(crate) fn split(&mut self) -> (&mut Tx, &Access, &Principal, &SiteRegistry) {
        (
            &mut *self.tx,
            &self.runtime.access,
            self.principal,
            &self.runtime.sites,
        )
    }

    /// The asset settings the app booted with.
    pub(crate) fn asset_settings(&self) -> &crate::asset::AssetSettings {
        &self.runtime.assets
    }

    /// The session of the request the dispatch runs for: the context that the transport set after
    /// `oxleaf::auth::authenticate` resolved it. `ChangePassword` keeps it. `None` outside such a
    /// context.
    pub(crate) fn session(&self) -> Option<CurrentUser> {
        self.session
    }

    /// Keeps what a step read or checked for the next step of the same dispatch, so that step need
    /// not read it again: `authorize` for `validate`, `validate` for `execute`. A second call
    /// replaces the first.
    pub(crate) fn carry<T: Any + Send + Sync>(&mut self, value: T) {
        self.carried = Some(Box::new(value));
    }

    /// Audits this dispatch under `code` instead of `META.audit_code`: a scheduled publish that is
    /// cancelled because its snapshot became invalid is audited as a cancelled schedule.
    pub(crate) fn audit_as(&mut self, code: &'static str) {
        self.audit_code = Some(code);
    }

    /// The audit code [`audit_as`](Self::audit_as) set, if any.
    pub(crate) fn audit_code(&self) -> Option<&'static str> {
        self.audit_code
    }

    /// Takes what the step before kept with [`carry`](Self::carry), when it is a `T`.
    pub(crate) fn carried<T: Any + Send + Sync>(&mut self) -> Option<T> {
        self.carried
            .take()?
            .downcast::<T>()
            .ok()
            .map(|value| *value)
    }
}

/// What `execute` returns.
pub struct Outcome<O> {
    /// What the dispatch returns to the caller.
    pub output: O,
    /// `false`: the action wrote nothing; the dispatcher rolls back and records nothing.
    pub changed: bool,
    /// What the audit entry of the change says beside what the dispatcher knows.
    pub audit: AuditDraft,
    /// `false` only for a coalescing autosave: no audit entry is appended.
    pub audit_entry: bool,
    /// In emission order; the first is the action's own event.
    pub events: Vec<Box<dyn ContentEvent>>,
}

impl<O> Outcome<O> {
    /// A change with its audit draft and its events.
    pub fn changed(output: O, audit: AuditDraft, events: Vec<Box<dyn ContentEvent>>) -> Outcome<O> {
        Outcome {
            output,
            changed: true,
            audit,
            audit_entry: true,
            events,
        }
    }

    /// A no-op: nothing is written, audited, emitted or recorded.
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

/// What the audit entry of a change says beside what the dispatcher knows. The dispatcher turns it
/// into an `oxleaf::audit::NewAuditEntry`.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditDraft {
    /// `None` only for `EmptyTrash`.
    pub target: Option<AuditTargetDraft>,
    /// A site handle; `None` for group-wide and install-wide changes.
    pub site: Option<String>,
    /// Set for a leaf target (also when `site` is set); `None` otherwise.
    pub site_group: Option<String>,
    /// A JSON object; the semantics owner defines its keys.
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

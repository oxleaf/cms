//! The action layer (docs/spec/actions.md): the one path every write takes and the reads beside
//! it, independent of any transport (D-ADMIN-18).
//!
//! - [`Principal`] (2): who an operation runs as, an [`Actor`] plus a [`Source`].
//! - [`Action`] (3.1): every write is one struct that implements it, with its [`ActionMeta`].
//!   It runs with an [`ActionCx`] and returns an [`Outcome`] with an [`AuditDraft`].
//! - [`ActionRegistry`] (3.2) and [`Dispatcher`] (3.3, 3.4): built once at boot; the dispatcher
//!   authorizes, validates, executes in one transaction, appends the audit entry, commits, then
//!   emits the events and records the write log entry.
//! - [`Error`] (4): the one typed error, with its payload ([`ErrorData`]) and its JSON form.
//! - Input and output schemas (5.1, [`Handle`]) and decoding (5.2).
//! - [`Read`], [`ReadRegistry`] (8): read operations, filtered by the principal's permissions;
//!   [`SchemaDescribe`] (8.4) is the first call of an agent.
//! - [`ContentEvent`] and [`events`] (9): emitted on the framework's event bus after the commit;
//!   each event derives the framework's `Event` and `Queueable`, so a listener may be queued.
//! - [`WriteLog`] (10): the writes of test mode, behind its endpoint `actions` (harness.md 5.4).
//!
//! The registries and the dispatcher are singletons of the app's container. Their public
//! signatures name no type of a transport: the CLI, the MCP server and the admin's transport
//! are thin adapters in their own modules.

// Every operation of this module returns `oxleaf::Error`, the one error type of
// docs/spec/actions.md 4.1, whose members the spec fixes.
#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose shape docs/spec/actions.md 4.1 fixes"
)]

mod catalogue;
mod decode;
mod describe;
mod dispatcher;
mod error;
mod event;
pub mod events;
mod meta;
mod principal;
mod read;
mod registry;
mod runtime;
mod schema;
mod write_log;

pub use self::describe::{SchemaDescribe, SchemaView, SiteGroupView, SiteView};
pub use self::dispatcher::Dispatcher;
pub use self::error::{Error, ErrorData, ErrorKind, InputIssue};
#[doc(hidden)]
pub use self::event::BusEvent;
pub use self::event::{ContentEvent, EventMeta};
pub use self::meta::{Action, ActionCx, ActionMeta, AuditDraft, Outcome, Permission};
pub use self::principal::{Actor, Principal, Source};
pub(crate) use self::read::ReadEntries;
pub use self::read::{Read, ReadCx, ReadEntry, ReadMeta, ReadRegistry};
pub use self::registry::{ActionEntry, ActionRegistry};
pub use self::schema::Handle;
pub use self::write_log::{WriteLog, WriteLogEntry};
/// The target of an audit entry as it is stored (3.1): `oxleaf::audit::AuditTargetDraft`.
pub use crate::audit::AuditTargetDraft;

pub(crate) use self::error::time_text;
/// Test mode loads a seed under it (docs/spec/harness.md 7.3).
#[cfg(feature = "testing")]
pub(crate) use self::event::CatchUnwind;
pub(crate) use self::event::Emitter;
#[cfg(feature = "testing")]
pub(crate) use self::event::Observer;
pub(crate) use self::runtime::Runtime;
pub(crate) use self::runtime::actor_ref;

/// Oxleaf's own entries of the action registry.
pub(crate) fn catalogue_actions() -> Vec<Result<ActionEntry, String>> {
    catalogue::actions()
}

/// Oxleaf's own entries of the read registry.
pub(crate) fn catalogue_reads() -> Vec<Result<ReadEntry, String>> {
    catalogue::reads()
}

//! The action layer: the one path every write takes and the reads beside it, independent of any
//! transport.
//!
//! - [`Principal`]: who an operation runs as, an [`Actor`] plus a [`Source`].
//! - [`Action`]: every write is one struct that implements it, with its [`ActionMeta`]. It runs
//!   with an [`ActionCx`] and returns an [`Outcome`] with an [`AuditDraft`].
//! - [`ActionRegistry`] and [`Dispatcher`]: built once at boot; the dispatcher authorizes,
//!   validates, executes in one transaction, appends the audit entry, commits, then emits the
//!   events and records the write log entry.
//! - [`Error`]: the one typed error, with its payload ([`ErrorData`]) and its JSON form.
//! - Input and output schemas ([`Handle`]) and decoding.
//! - [`Read`], [`ReadRegistry`]: read operations, filtered by the principal's permissions;
//!   [`SchemaDescribe`] is the first call of an agent.
//! - [`ContentEvent`] and [`events`]: emitted on the framework's event bus after the commit; each
//!   event derives the framework's `Event` and `Queueable`, so a listener may be queued.
//! - [`WriteLog`]: the writes of test mode, behind its endpoint `actions`.
//! - [`Extension`] and [`ExtensionBuilder`]: another crate adds actions, reads, capabilities,
//!   audit codes and target kinds under a namespace of its own; [`ExtensionList`] lists what each
//!   registered extension registers.
//!
//! The registries and the dispatcher are singletons of the app's container. Their public
//! signatures name no type of a transport: the CLI, the MCP server and the admin's transport
//! are thin adapters in their own modules.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod catalogue;
mod decode;
mod describe;
mod dispatcher;
mod error;
mod event;
pub mod events;
mod extension;
mod extension_list;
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
pub use self::extension::{Extension, ExtensionBuilder};
pub(crate) use self::extension::{
    Extensions, RegisteredExtension, is_key_segment, is_namespace_form,
};
pub use self::extension_list::{
    CapabilityScope, ExtensionActionView, ExtensionCapabilityView, ExtensionList,
    ExtensionListView, ExtensionReadView, ExtensionView,
};
pub use self::meta::{Action, ActionCx, ActionMeta, AuditDraft, Outcome, Permission};
pub use self::principal::{Actor, Principal, Source};
pub(crate) use self::read::ReadEntries;
pub use self::read::{Read, ReadCx, ReadEntry, ReadMeta, ReadRegistry};
pub use self::registry::{ActionEntry, ActionRegistry};
pub use self::schema::Handle;
#[cfg(feature = "testing")]
pub(crate) use self::schema::output_schema;
pub use self::write_log::{WriteLog, WriteLogEntry};
/// The target of an audit entry as it is stored: `oxleaf::audit::AuditTargetDraft`.
pub use crate::audit::AuditTargetDraft;

pub(crate) use self::error::time_text;
/// The catch-up of scheduled changes runs its read and job under it; test mode loads a seed under
/// it.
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

/// The entries of the read registry, in registration order, or the first problem: an entry whose
/// schema could not be built, or `duplicate read name: <name>`.
pub(crate) fn read_entries(
    entries: impl IntoIterator<Item = Result<ReadEntry, String>>,
) -> Result<Vec<ReadEntry>, String> {
    let mut built: Vec<ReadEntry> = Vec::new();
    for entry in entries {
        let entry = entry?;
        if built.iter().any(|other| other.meta.name == entry.meta.name) {
            return Err(format!("duplicate read name: {}", entry.meta.name));
        }
        built.push(entry);
    }
    Ok(built)
}

/// Oxleaf's own entries of the read registry.
pub(crate) fn catalogue_reads() -> Vec<Result<ReadEntry, String>> {
    catalogue::reads()
}

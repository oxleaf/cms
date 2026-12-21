//! Read operations: the `Read` trait, its context and the read registry, which runs a read as a
//! principal.

use std::future::Future;
use std::sync::Arc;

use laravel::time::Timestamp;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::registry::BoxFuture;
use super::runtime::{conceal, user_only};
use super::{Error, ErrorData, ErrorKind, Permission, Principal, Runtime, decode, schema};
use crate::audit::AuditLog;
use crate::auth::{Access, CurrentUser, with_loaded_token};
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;
use crate::storage::{Storage, StorageRead};

/// A read operation: one Rust struct that is its input. A read writes no audit entry, emits no
/// event, is not recorded in the write log and changes no version.
///
/// `run` is written as `async fn` in an implementation; its future must be `Send`.
pub trait Read: Sized + Send + Sync + 'static + DeserializeOwned + schemars::JsonSchema {
    /// What the read returns, in its JSON form on the transports.
    type Output: Serialize + schemars::JsonSchema + Send;
    /// What the registry and the transports know of the read.
    const META: ReadMeta;

    /// Runs the read as `cx.principal()`, filtered by its permissions.
    fn run(self, cx: &ReadCx<'_>) -> impl Future<Output = Result<Self::Output, Error>> + Send;
}

/// What the registry and the transports know of a read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadMeta {
    /// `"leaf_get"`: the wire name and MCP tool name; CLI command `oxleaf:leaf:get`.
    pub name: &'static str,
    /// `"LeafGet"`: the input struct's name, the `title` of its input schema.
    pub struct_name: &'static str,
    /// `"Get a leaf"`: shown by `--help` and as the MCP tool title.
    pub title: &'static str,
    /// One to three English sentences for agents and `--help`.
    pub description: &'static str,
    /// Any one of these, somewhere: used to list tools and commands.
    pub needs: &'static [Permission],
    /// `true`: `PermissionDenied` (reason `user_only`) for every `Actor::Token` and
    /// `Actor::Extension`.
    pub user_only: bool,
    /// Has a generated CLI command.
    pub cli: bool,
    /// Has a generated MCP tool.
    pub mcp: bool,
}

/// What a read sees: the principal, the app clock's now, the schema description, the sites,
/// permission evaluation and read access to storage. No transaction, no way to write content; the
/// one thing a read records is presence, through the presence store.
pub struct ReadCx<'a> {
    principal: &'a Principal,
    now: Timestamp,
    runtime: &'a Runtime,
    /// The signed-in session the transport ran the read in, if any.
    session: Option<CurrentUser>,
}

impl std::fmt::Debug for ReadCx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadCx")
            .field("principal", &self.principal)
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

impl ReadCx<'_> {
    /// Who reads.
    #[must_use]
    pub fn principal(&self) -> &Principal {
        self.principal
    }

    /// The app clock's now, read once for the read.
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

    /// The route configuration registered at boot, also available outside a request.
    pub(crate) fn delivery(&self) -> &crate::delivery::Delivery {
        &self.runtime.delivery
    }

    /// Permission evaluation.
    #[must_use]
    pub fn access(&self) -> &Access {
        &self.runtime.access
    }

    /// Committed content, read through the storage contract. It answers for every leaf and site,
    /// without a permission check: a read that returns what it finds here checks the principal
    /// with [`access`](Self::access) first.
    #[must_use]
    pub fn storage(&self) -> &dyn StorageRead {
        &*self.runtime.storage
    }

    /// The storage handle as a source of `oxleaf::query`, for the reads that run a `LeafQuery`.
    pub(crate) fn source(&self) -> &Arc<dyn Storage> {
        &self.runtime.storage
    }

    /// The asset settings the app booted with.
    pub(crate) fn asset_settings(&self) -> &crate::asset::AssetSettings {
        &self.runtime.assets
    }

    /// The registered extensions, for `extension_list`.
    pub(crate) fn extensions(&self) -> &super::Extensions {
        &self.runtime.extensions
    }

    /// The audit log, for `audit_list` and `audit_get`.
    pub(crate) fn audit(&self) -> &AuditLog {
        &self.runtime.audit
    }

    /// Reads on the default connection: the auth tables and the roles.
    pub(crate) fn reader(&self) -> &crate::storage::Reader {
        &self.runtime.reader
    }

    /// The presence store, for `presence_poll`: the one state a read records that is not content.
    pub(crate) fn presence(&self) -> &crate::editorial::presence::PresenceStore {
        &self.runtime.presence
    }

    /// The session of the request the read runs for: the context that the transport set after
    /// `oxleaf::auth::authenticate` resolved it (`session_get`). `None` outside such a context.
    pub(crate) fn session(&self) -> Option<CurrentUser> {
        self.session
    }
}

/// How the dynamic path runs one entry: decode, run, encode.
type RunRead = for<'a> fn(
    &'a ReadRegistry,
    &'a Principal,
    Value,
    &'a [String],
) -> BoxFuture<'a, Result<Value, Error>>;

/// One read of the registry.
#[derive(Clone)]
pub struct ReadEntry {
    /// The read's `META`.
    pub meta: ReadMeta,
    /// `None` for Oxleaf's own reads; the extension's namespace for an extension's read.
    pub namespace: Option<&'static str>,
    /// JSON Schema 2020-12 of the input struct.
    pub input_schema: Value,
    /// JSON Schema 2020-12 of `Read::Output`.
    pub output_schema: Value,
    run: RunRead,
    /// The optional input fields that never take `null`.
    non_nullable: Vec<String>,
    /// Registers the entry's generated command.
    command: crate::cli::Register,
}

impl std::fmt::Debug for ReadEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadEntry")
            .field("meta", &self.meta)
            .field("namespace", &self.namespace)
            .field("input_schema", &self.input_schema)
            .field("output_schema", &self.output_schema)
            .finish_non_exhaustive()
    }
}

impl ReadEntry {
    /// The entry of `R`, its schemas generated now.
    ///
    /// # Errors
    ///
    /// A sentence when the input struct does not fit the input rules.
    pub(crate) fn of<R: Read>() -> Result<ReadEntry, String> {
        let input = schema::input_schema::<R>(R::META.struct_name, R::META.description)?;
        Ok(ReadEntry {
            meta: R::META,
            namespace: None,
            input_schema: input.schema,
            output_schema: schema::output_schema::<R::Output>(),
            run: run::<R>,
            non_nullable: input.non_nullable,
            command: crate::cli::read_command::<R>,
        })
    }

    /// The hook that registers the entry's generated command.
    pub(crate) fn command(&self) -> crate::cli::Register {
        self.command
    }
}

fn run<'a, R: Read>(
    registry: &'a ReadRegistry,
    principal: &'a Principal,
    input: Value,
    non_nullable: &'a [String],
) -> BoxFuture<'a, Result<Value, Error>> {
    Box::pin(async move {
        let read: R = decode::decode(R::META.name, input, non_nullable)?;
        let output = registry.execute(principal, read).await?;
        serde_json::to_value(output).map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                format!("the output of {} does not serialize: {error}", R::META.name),
                ErrorData::None,
            )
        })
    })
}

/// The entries of the read registry, built once at boot: an instance of the app's container,
/// from which [`ReadRegistry`] is built.
pub(crate) struct ReadEntries(pub(crate) Vec<ReadEntry>);

/// The app's read registry over its entries and runtime.
#[laravel::container::singleton]
async fn read_registry(
    entries: Arc<ReadEntries>,
    runtime: Arc<Runtime>,
) -> laravel::Result<ReadRegistry> {
    Ok(ReadRegistry::new(entries.0.clone(), runtime))
}

/// Every read operation of the app, sorted by name. A singleton of the app's container.
pub struct ReadRegistry {
    entries: Vec<ReadEntry>,
    runtime: Arc<Runtime>,
}

impl std::fmt::Debug for ReadRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadRegistry")
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

impl ReadRegistry {
    /// The registry of `entries` over the app's services.
    pub(crate) fn new(mut entries: Vec<ReadEntry>, runtime: Arc<Runtime>) -> ReadRegistry {
        entries.sort_by(|a, b| a.meta.name.cmp(b.meta.name));
        ReadRegistry { entries, runtime }
    }

    /// Every entry, sorted by name.
    #[must_use]
    pub fn all(&self) -> &[ReadEntry] {
        &self.entries
    }

    /// The entry with this name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ReadEntry> {
        self.entries
            .binary_search_by(|entry| entry.meta.name.cmp(name))
            .ok()
            .map(|index| &self.entries[index])
    }

    /// Runs a read as `principal`: the typed path.
    ///
    /// # Errors
    ///
    /// `Unauthenticated` for a principal whose user is not active; `PermissionDenied` with
    /// `reason: "user_only"` for a token or an extension's own actor on a user-only read, and with
    /// `reason: "extension_scope"` for an extension's own actor on a read outside its namespace;
    /// the read's own errors.
    pub async fn run<R: Read>(&self, principal: &Principal, read: R) -> Result<R::Output, Error> {
        let outcome = async {
            let token = self.runtime.authenticate(principal).await?;
            with_loaded_token(token, self.execute(principal, read)).await
        };
        outcome.await.map_err(conceal)
    }

    /// Runs the read named `name` with a JSON input: the dynamic path of every adapter.
    ///
    /// # Errors
    ///
    /// In this order: `Unauthenticated`; `NotFound` with `resource: "read"` for a name that is not
    /// in the registry; `InvalidInput` when the input does not decode; then as [`run`](Self::run).
    pub async fn run_json(
        &self,
        principal: &Principal,
        name: &str,
        input: Value,
    ) -> Result<Value, Error> {
        let outcome = async {
            let token = self.runtime.authenticate(principal).await?;
            let entry = self
                .get(name)
                .ok_or_else(|| Error::not_found("read", name))?;
            with_loaded_token(
                token,
                (entry.run)(self, principal, input, &entry.non_nullable),
            )
            .await
        };
        outcome.await.map_err(conceal)
    }

    /// The user-only check and an extension's scope, then the read.
    async fn execute<R: Read>(&self, principal: &Principal, read: R) -> Result<R::Output, Error> {
        let namespace = self.get(R::META.name).and_then(|entry| entry.namespace);
        user_only(R::META.user_only, R::META.name, namespace, principal)?;
        let cx = ReadCx {
            principal,
            now: self.runtime.clock.now(),
            runtime: &self.runtime,
            session: crate::auth::session::signed_in(),
        };
        read.run(&cx).await
    }
}

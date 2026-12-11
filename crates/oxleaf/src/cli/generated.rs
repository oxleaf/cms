//! The generated commands: one per registry entry with `meta.cli`, named
//! `oxleaf:<resource>:<verb>`.
//!
//! A command's clap definition takes every argument raw. Running it reads the entry from the
//! [`Catalog`], parses the arguments (`args.rs`), resolves the actor, runs the catch-up of
//! scheduled changes and calls `Dispatcher::dispatch_json` or `ReadRegistry::run_json`; nothing
//! else. It boots the app in console context, runs one operation in that process and exits with
//! the code of the error kind.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::console::clap::builder::ValueParser;
use laravel::console::clap::{self, ArgAction};
use laravel::console::{Command, Console};
use serde_json::Value;

use super::args::{self, Fields};
use super::asset_file;
use super::output::{self, Output};
use super::{CliEnvironment, command_name};
use crate::action::{
    Action, ActionRegistry, Dispatcher, Error, ErrorData, ErrorKind, Principal, Read, ReadEntry,
    ReadRegistry,
};
use crate::auth::UserStatus;
use crate::storage::Storage;

/// The id of the one argument of a generated command: everything after the command name.
const ARGUMENTS: &str = "arguments";

/// The message of a command without an actor.
pub(crate) const NO_ACTOR: &str = "No actor. Pass --as <email> or set OXLEAF_TOKEN.";

/// The message of every other `unauthenticated` answer: an unknown email, a user who is not active,
/// a token that is not valid. It never says which.
const NOT_AUTHENTICATED: &str = "The principal is not authenticated.";

/// What a generated command runs: an action by its wire name, or a read by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    Action(&'static str),
    Read(&'static str),
}

impl Operation {
    /// The wire name: the action's or the read's.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Operation::Action(name) | Operation::Read(name) => name,
        }
    }
}

/// What a generated command knows of its entry: its title, description and input schema, for the
/// flags and `--help`. Built once in the `register` phase, so `--help` needs no database.
#[derive(Debug)]
pub(crate) struct Catalog {
    entries: Vec<CatalogEntry>,
}

#[derive(Debug)]
pub(crate) struct CatalogEntry {
    pub(crate) operation: Operation,
    pub(crate) title: &'static str,
    pub(crate) description: &'static str,
    pub(crate) input_schema: Value,
}

impl Catalog {
    /// The entries with `meta.cli` of both registries.
    pub(crate) fn of(actions: &ActionRegistry, reads: &[ReadEntry]) -> Catalog {
        let actions = actions
            .all()
            .iter()
            .filter(|entry| entry.meta.cli)
            .map(|entry| CatalogEntry {
                operation: Operation::Action(entry.meta.wire_name),
                title: entry.meta.title,
                description: entry.meta.description,
                input_schema: entry.input_schema.clone(),
            });
        let reads = reads
            .iter()
            .filter(|entry| entry.meta.cli)
            .map(|entry| CatalogEntry {
                operation: Operation::Read(entry.meta.name),
                title: entry.meta.title,
                description: entry.meta.description,
                input_schema: entry.input_schema.clone(),
            });
        Catalog {
            entries: actions.chain(reads).collect(),
        }
    }

    fn get(&self, operation: Operation) -> Option<&CatalogEntry> {
        self.entries
            .iter()
            .find(|entry| entry.operation == operation)
    }
}

/// The generated command of an action.
pub(crate) struct ActionCommand<A> {
    arguments: Vec<String>,
    action: PhantomData<fn() -> A>,
}

/// The generated command of a read.
pub(crate) struct ReadCommand<R> {
    arguments: Vec<String>,
    read: PhantomData<fn() -> R>,
}

impl<A: Action> clap::CommandFactory for ActionCommand<A> {
    fn command() -> clap::Command {
        definition(A::META.wire_name, A::META.title)
    }

    fn command_for_update() -> clap::Command {
        Self::command()
    }
}

impl<A: Action> clap::FromArgMatches for ActionCommand<A> {
    fn from_arg_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        Ok(ActionCommand {
            arguments: raw_arguments(matches),
            action: PhantomData,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &clap::ArgMatches) -> Result<(), clap::Error> {
        self.arguments = raw_arguments(matches);
        Ok(())
    }
}

impl<A: Action> clap::Parser for ActionCommand<A> {}

impl<A: Action> Command for ActionCommand<A> {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        run(
            Operation::Action(A::META.wire_name),
            &self.arguments,
            console,
        )
        .await
    }
}

impl<R: Read> clap::CommandFactory for ReadCommand<R> {
    fn command() -> clap::Command {
        definition(R::META.name, R::META.title)
    }

    fn command_for_update() -> clap::Command {
        Self::command()
    }
}

impl<R: Read> clap::FromArgMatches for ReadCommand<R> {
    fn from_arg_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        Ok(ReadCommand {
            arguments: raw_arguments(matches),
            read: PhantomData,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &clap::ArgMatches) -> Result<(), clap::Error> {
        self.arguments = raw_arguments(matches);
        Ok(())
    }
}

impl<R: Read> clap::Parser for ReadCommand<R> {}

impl<R: Read> Command for ReadCommand<R> {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        run(Operation::Read(R::META.name), &self.arguments, console).await
    }
}

/// The clap definition of a generated command: its name, its title as the summary of the app's
/// command list, no help flag of clap's, and one argument that takes everything raw.
fn definition(wire_name: &str, title: &'static str) -> clap::Command {
    clap::Command::new(intern(command_name(wire_name)))
        .about(title)
        .disable_help_flag(true)
        .arg(
            clap::Arg::new(ARGUMENTS)
                .num_args(0..)
                .trailing_var_arg(true)
                .allow_hyphen_values(true)
                .value_parser(ValueParser::os_string())
                .action(ArgAction::Append),
        )
}

/// The raw arguments of a run.
fn raw_arguments(matches: &clap::ArgMatches) -> Vec<String> {
    matches
        .get_many::<OsString>(ARGUMENTS)
        .map(|values| {
            values
                .map(|value| value.to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// A command name as the `&'static str` clap needs: the framework's clap has no owned names.
/// Each distinct name is leaked once per process, however many apps register it.
fn intern(name: String) -> &'static str {
    static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = names.get(name.as_str()) {
        return known;
    }
    let leaked: &'static str = Box::leak(name.into_boxed_str());
    names.insert(leaked);
    leaked
}

/// Runs a generated command and returns its exit code.
async fn run(operation: Operation, raw: &[String], console: &mut Console) -> laravel::Result<u8> {
    let catalog: Arc<Catalog> = laravel::resolve::<Catalog>().await?.into();
    let Some(entry) = catalog.get(operation) else {
        return Err(laravel::Error::msg(format!(
            "oxleaf: no generated command for {}",
            operation.name()
        )));
    };
    let command = command_name(operation.name());
    let fields = Fields::of(&entry.input_schema);
    // `oxleaf:asset:create` also takes a local file in place of an upload.
    let takes_file = operation == Operation::Action(asset_file::ACTION);
    let (file, raw) = if takes_file {
        match asset_file::take(raw) {
            Ok((file, rest)) => (Ok(file), rest),
            Err(error) => (Err(error), raw.to_vec()),
        }
    } else {
        (Ok(None), raw.to_vec())
    };
    let parsed = args::parse(&raw, &fields, &command, read_standard_input);
    let output = Output::new(parsed.json);

    if parsed.help {
        let mut help = output::help(entry, &command, &fields);
        if takes_file {
            help.push_str(asset_file::HELP);
        }
        console.line(help);
        return Ok(0);
    }
    // The actor first, then the rest of the arguments...
    let principal = match parsed.actor {
        Ok(email) => principal(email.as_deref()).await,
        Err(error) => Err(error),
    };
    let principal = match principal {
        Ok(principal) => principal,
        Err(error) => return Ok(output.error(console, &error)),
    };
    let input = match parsed.input {
        Ok(input) => input,
        Err(error) => return Ok(output.error(console, &error)),
    };
    let input = match file {
        Ok(Some(file)) => match asset_file::stage(&principal, &file, input).await {
            Ok(input) => input,
            Err(error) => return Ok(output.error(console, &error)),
        },
        Ok(None) => input,
        Err(error) => return Ok(output.error(console, &error)),
    };
    // ...then the catch-up of scheduled changes, right before the one dispatch or read, so a
    // schedule whose time has come is executed first (editorial-access.md 6.6). It runs on this
    // task, in process too, and joins a transaction the caller has open; its failures go to the
    // log, never to the output or the exit code.
    crate::editorial::DueGate::catch_up_current().await;
    let result = match operation {
        Operation::Action(wire_name) => {
            let dispatcher: Arc<Dispatcher> = laravel::resolve::<Dispatcher>().await?.into();
            dispatcher.dispatch_json(&principal, wire_name, input).await
        }
        Operation::Read(name) => {
            let reads: Arc<ReadRegistry> = laravel::resolve::<ReadRegistry>().await?.into();
            reads.run_json(&principal, name, input).await
        }
    };
    Ok(match result {
        Ok(value) => {
            output.success(console, &value);
            0
        }
        Err(error) => output.error(console, &error),
    })
}

/// Standard input, read to its end: `--input -`.
fn read_standard_input() -> std::io::Result<String> {
    let mut text = String::new();
    super::stdin::read_to_string(&mut text)?;
    Ok(text)
}

/// The principal of a command: `--as <email>`, the active user with that email compared without
/// case, as `(User, Cli)`; `--as` wins over `OXLEAF_TOKEN`. Without `--as`, an `OXLEAF_TOKEN` that
/// is set and not empty is checked as on `/mcp` (`authenticate_token`), and its token acts as
/// `(Token, Cli)`. Without either, `Unauthenticated`.
async fn principal(email: Option<&str>) -> Result<Principal, Error> {
    let Some(email) = email else {
        let environment: Arc<CliEnvironment> = laravel::resolve::<CliEnvironment>()
            .await
            .map_err(|_| unauthenticated(NO_ACTOR))?
            .into();
        let Some(secret) = environment.token.as_deref() else {
            return Err(unauthenticated(NO_ACTOR));
        };
        return match crate::auth::authenticate_token(secret).await {
            Ok(identity) => Ok(Principal::cli_token(identity.token, identity.owner)),
            // An unknown, expired or revoked token, or one whose owner is not active: the one
            // message of every other failure.
            Err(error) if error.kind == ErrorKind::Unauthenticated => {
                Err(unauthenticated(NOT_AUTHENTICATED))
            }
            // A failed database keeps its cause, which `Output::error` writes to the log and never
            // to the output.
            Err(error) => Err(error),
        };
    };
    let storage: Arc<dyn Storage> = laravel::resolve::<dyn Storage>()
        .await
        .map_err(|error| Error::new(ErrorKind::Internal, format!("{error:#}"), ErrorData::None))?
        .into();
    let mut tx = storage.begin().await.map_err(Error::from)?;
    let key = crate::auth::store::email_key(email);
    let user = crate::auth::store::find_user_by_email_key(&mut tx, &key).await;
    tx.rollback().await.map_err(Error::from)?;
    match user? {
        Some(user) if user.status == UserStatus::Active => Ok(Principal::cli_user(user.id)),
        _ => Err(unauthenticated(NOT_AUTHENTICATED)),
    }
}

fn unauthenticated(message: &str) -> Error {
    Error::new(ErrorKind::Unauthenticated, message, ErrorData::None)
}

//! `oxleaf:mcp`: the MCP server over standard input and output.
//!
//! `./app oxleaf:mcp` serves the same [`McpServer`] as `/mcp` for a local agent, one JSON-RPC
//! message per line, until standard input closes (exit 0).
//!
//! 1. The principal comes from `OXLEAF_TOKEN` (read once, at boot, into `CliEnvironment`),
//!    checked with `authenticate_token` when the command starts. Without a valid token the
//!    command writes `Error::to_json()` (kind `unauthenticated`) to standard error and exits 3;
//!    standard output stays empty.
//! 2. Actions and reads run as `Principal::mcp(token, owner)`: source `mcp`, the token as actor.
//!    The tool set, the definitions, the results and the errors are the HTTP ones; both protocol
//!    revisions are served.
//! 3. The token is checked again for every request ([`StdioServer`]). Once it is no longer
//!    valid, the request is answered with the JSON-RPC error -32001 `unauthenticated`, and the
//!    command exits 3 as soon as that answer is written ([`Watched`]).
//! 4. Standard output carries only MCP messages: nothing here writes to the console's standard
//!    output, and the framework logs to the log channel. When the log channel writes to standard
//!    output, the command refuses to start: a message on standard error, exit 10, nothing on
//!    standard output. The boot recognises the command from the process's arguments and then writes
//!    none of Oxleaf's boot log lines (the test-mode warning among them), so the refusal comes
//!    before any of them ([`refuses_to_start`]).
//! 5. The time limit of `OXLEAF_MCP_TIMEOUT_MS` applies (`McpServer` runs every `tools/list` and
//!    `tools/call` under it). The body limit and the rate limit are stages of the route `/mcp` and
//!    do not apply.
//! 6. Before each `tools/call`, after the token check, the command runs the catch-up of scheduled
//!    changes (editorial-access.md 6.6), as the global middleware does for `/mcp`.
//!
//! The framework's request context does not follow `rmcp` into the tasks it spawns, so the handler
//! holds the command's context and re-enters it.

use std::borrow::Cow;
use std::ffi::OsString;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use laravel::config::Config;
use laravel::config::logging::{Destination, Logging};
use laravel::console::{Command, Console, clap};
use rmcp::model::{
    ClientNotification, ClientRequest, ErrorCode, JsonRpcMessage, ProtocolVersion, ServerConfig,
    ServerResult,
};
use rmcp::service::{
    NotificationContext, RequestContext, RxJsonRpcMessage, ServerInitializeError, TxJsonRpcMessage,
};
use rmcp::transport::Transport;
use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, Service, ServiceExt};
use tokio::sync::Notify;

use super::limits;
use super::server::{McpServer, Shared};
use crate::action::{Error, ErrorData, ErrorKind, Principal};
use crate::cli::CliEnvironment;
use crate::install::OxleafConfig;

/// The name of the command.
pub(crate) const COMMAND: &str = "oxleaf:mcp";

/// The JSON-RPC error of a request whose token is no longer valid.
const TOKEN_INVALID: ErrorCode = ErrorCode(-32001);

/// Its message, exactly.
const TOKEN_INVALID_MESSAGE: &str = "unauthenticated";

/// The exit code of a refusal because the log channel writes to standard output.
const LOGS_ON_STDOUT: u8 = 10;

/// The message of that refusal, on standard error.
const LOGS_ON_STDOUT_MESSAGE: &str = "oxleaf: oxleaf:mcp refuses to start: the log channel writes to standard output, which carries only MCP messages; set LOG_CHANNEL to stderr or daily.";

/// The message of a start without `OXLEAF_TOKEN`.
const NO_TOKEN: &str = "No agent token. Set OXLEAF_TOKEN.";

/// Serve the MCP server over standard input and output, as the agent token of `OXLEAF_TOKEN`.
#[derive(clap::Parser, Debug)]
#[command(name = "oxleaf:mcp")]
pub(crate) struct McpCommand;

impl Command for McpCommand {
    // It runs until standard input closes.
    const LONG_RUNNING: bool = true;

    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        // Rule 4: before anything is read or written.
        if logs_to_stdout(&laravel::config::config().logging) {
            console.error(LOGS_ON_STDOUT_MESSAGE);
            return Ok(LOGS_ON_STDOUT);
        }
        // Rule 1: the token of `OXLEAF_TOKEN`, checked as on `/mcp`.
        let environment: Arc<CliEnvironment> = laravel::resolve::<CliEnvironment>().await?.into();
        let Some(secret) = environment.token.clone() else {
            return Ok(refuse(
                console,
                &Error::new(ErrorKind::Unauthenticated, NO_TOKEN, ErrorData::None),
            ));
        };
        let identity = match crate::auth::authenticate_token(&secret).await {
            Ok(identity) => identity,
            // An unknown, expired or revoked token, or one whose owner is not active: one answer.
            Err(error) if error.kind == ErrorKind::Unauthenticated => {
                return Ok(refuse(console, &crate::auth::token::unauthenticated()));
            }
            Err(error) => return Ok(refuse(console, &internal(&error))),
        };
        let time_limit = limits::time_limit(laravel::config().section::<OxleafConfig>());
        let shared = Shared::current(time_limit).await?;
        let server = StdioServer {
            server: McpServer::stdio(shared, Principal::mcp(identity.token, identity.owner)),
            secret,
        };
        serve(server).await
    }
}

/// Whether the boot is that of a process that runs `oxleaf:mcp` with a log channel on standard
/// output: such a boot writes none of Oxleaf's log lines, so standard output stays empty until the
/// command refuses to start. The framework names the command only after the boot, so the process's
/// arguments tell.
pub(crate) fn refuses_to_start(config: &Config) -> bool {
    logs_to_stdout(&config.logging) && runs_this_command(std::env::args_os().skip(1))
}

/// Whether a log channel writes to standard output.
fn logs_to_stdout(logging: &Logging) -> bool {
    logging
        .channels
        .iter()
        .any(|channel| channel.destination == Destination::Stdout)
}

/// Whether the command these arguments (the program's name left out) run is `oxleaf:mcp`: the
/// first argument that is not one of the framework's global options.
fn runs_this_command(arguments: impl IntoIterator<Item = OsString>) -> bool {
    arguments
        .into_iter()
        .find(|argument| !is_global_option(argument))
        .is_some_and(|command| command == COMMAND)
}

/// The global options of the framework's console, which may stand before the command's name:
/// `--no-interaction`, `--quiet` and `--verbose`, or their short forms `-n`, `-q` and `-v`,
/// alone or combined (`-qv`, `-vvv`). The framework applies the same rule before it parses the
/// command but does not export it.
const GLOBAL_OPTIONS: [(&str, char); 3] =
    [("no-interaction", 'n'), ("quiet", 'q'), ("verbose", 'v')];

fn is_global_option(argument: &OsString) -> bool {
    let Some(argument) = argument.to_str() else {
        return false;
    };
    if let Some(long) = argument.strip_prefix("--") {
        return GLOBAL_OPTIONS.iter().any(|(name, _)| *name == long);
    }
    argument.strip_prefix('-').is_some_and(|flags| {
        !flags.is_empty()
            && flags
                .chars()
                .all(|flag| GLOBAL_OPTIONS.iter().any(|(_, short)| *short == flag))
    })
}

/// Writes a refusal to start on standard error as one line of `Error::to_json()` and returns its
/// exit code; standard output stays empty.
fn refuse(console: &mut Console, error: &Error) -> u8 {
    console.error(error.to_json().to_string());
    error.kind.exit_code()
}

/// An `internal` error whose cause goes to the log, never to the output.
fn internal(cause: &Error) -> Error {
    laravel::report(laravel::Error::msg(format!("oxleaf: {}", cause.message)));
    Error::new(ErrorKind::Internal, "Internal error.", ErrorData::None)
}

/// Serves `server` over standard input and output until standard input closes (exit 0) or the
/// answer to a request with a token that is no longer valid has been written (exit 3).
async fn serve(server: StdioServer) -> laravel::Result<u8> {
    let invalid = Arc::new(TokenInvalid::default());
    let (stdin, stdout) = rmcp::transport::stdio();
    let transport = Watched {
        inner: AsyncRwTransport::new_server(stdin, stdout),
        invalid: Arc::clone(&invalid),
    };
    let unauthenticated = ErrorKind::Unauthenticated.exit_code();

    // Until a lifecycle starts (a legacy `initialize`, or the first modern request that is no
    // `server/discover`), `rmcp` answers in the handshake.
    let running = match first(server.serve(transport), invalid.answered()).await {
        Either::Left(Ok(running)) => running,
        // Standard input closed before a lifecycle started, after `server/discover` perhaps.
        Either::Left(Err(ServerInitializeError::ConnectionClosed(_))) => {
            return Ok(if invalid.was_answered() {
                unauthenticated
            } else {
                0
            });
        }
        Either::Left(Err(_)) if invalid.was_answered() => return Ok(unauthenticated),
        Either::Left(Err(error)) => {
            return Err(laravel::Error::msg(format!("oxleaf: oxleaf:mcp: {error}")));
        }
        Either::Right(()) => return Ok(unauthenticated),
    };
    let cancel = running.cancellation_token();
    match first(running.waiting(), invalid.answered()).await {
        Either::Left(Ok(_)) => Ok(if invalid.was_answered() {
            unauthenticated
        } else {
            0
        }),
        Either::Left(Err(error)) => {
            Err(laravel::Error::msg(format!("oxleaf: oxleaf:mcp: {error}")))
        }
        Either::Right(()) => {
            cancel.cancel();
            Ok(unauthenticated)
        }
    }
}

/// The handler of `oxleaf:mcp`: the command's [`McpServer`], with the token checked again before
/// every request.
struct StdioServer {
    server: McpServer,
    /// The secret of `OXLEAF_TOKEN`; never logged.
    secret: String,
}

impl StdioServer {
    /// Checks the token again, as on `/mcp`, inside the command's context.
    ///
    /// # Errors
    ///
    /// The JSON-RPC error -32001 `unauthenticated` once the token is no longer valid; -32603 with
    /// `Error::to_json()` as `data` when the check itself fails (the database).
    async fn check_token(&self) -> Result<(), McpError> {
        match self
            .server
            .scoped(crate::auth::authenticate_token(&self.secret))
            .await?
        {
            Ok(_) => Ok(()),
            Err(error) if error.kind == ErrorKind::Unauthenticated => {
                Err(McpError::new(TOKEN_INVALID, TOKEN_INVALID_MESSAGE, None))
            }
            Err(error) => {
                let error = internal(&error);
                Err(McpError::internal_error(
                    error.message.clone(),
                    Some(error.to_json()),
                ))
            }
        }
    }
}

impl Service<RoleServer> for StdioServer {
    async fn handle_request(
        &self,
        request: ClientRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<ServerResult, McpError> {
        self.check_token().await?;
        // Rule 6: a scheduled change whose time has come is executed before the call.
        if matches!(request, ClientRequest::CallToolRequest(_)) {
            self.server
                .scoped(crate::editorial::DueGate::catch_up_current())
                .await?;
        }
        self.server.handle_request(request, context).await
    }

    async fn handle_notification(
        &self,
        notification: ClientNotification,
        context: NotificationContext<RoleServer>,
    ) -> Result<(), McpError> {
        self.server.handle_notification(notification, context).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerHandler::get_info(&self.server)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        ServerHandler::supported_protocol_versions(&self.server)
    }
}

/// Whether the answer -32001 has been written, and the wake-up of the command waiting for it.
#[derive(Default)]
struct TokenInvalid {
    answered: AtomicBool,
    notify: Notify,
}

impl TokenInvalid {
    fn mark(&self) {
        self.answered.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    fn was_answered(&self) -> bool {
        self.answered.load(Ordering::SeqCst)
    }

    /// Completes once the answer has been written.
    async fn answered(&self) {
        if !self.was_answered() {
            self.notify.notified().await;
        }
    }
}

/// The standard input and output transport, watched for the answer -32001: once that answer is
/// written and flushed, the command may exit 3 without losing it.
struct Watched<T> {
    inner: T,
    invalid: Arc<TokenInvalid>,
}

impl<T: Transport<RoleServer>> Transport<RoleServer> for Watched<T> {
    type Error = T::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let token_invalid =
            matches!(&item, JsonRpcMessage::Error(error) if error.error.code == TOKEN_INVALID);
        let sent = self.inner.send(item);
        let invalid = Arc::clone(&self.invalid);
        async move {
            let result = sent.await;
            if token_invalid {
                invalid.mark();
            }
            result
        }
    }

    fn receive(&mut self) -> impl Future<Output = Option<RxJsonRpcMessage<RoleServer>>> + Send {
        self.inner.receive()
    }

    fn close(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.inner.close()
    }
}

/// One of two outcomes.
enum Either<L, R> {
    Left(L),
    Right(R),
}

/// Runs both futures and returns the outcome of the first that finishes (the left one when both
/// are ready); the other is dropped.
async fn first<L: Future, R: Future>(left: L, right: R) -> Either<L::Output, R::Output> {
    let mut left = pin!(left);
    let mut right = pin!(right);
    std::future::poll_fn(|cx| {
        if let Poll::Ready(output) = left.as_mut().poll(cx) {
            return Poll::Ready(Either::Left(output));
        }
        if let Poll::Ready(output) = right.as_mut().poll(cx) {
            return Poll::Ready(Either::Right(output));
        }
        Poll::Pending
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_command_is_the_first_argument_that_is_no_global_option() {
        assert!(runs_this_command(arguments(&["oxleaf:mcp"])));
        assert!(runs_this_command(arguments(&["-q", "oxleaf:mcp"])));
        assert!(runs_this_command(arguments(&[
            "-vvv",
            "--quiet",
            "oxleaf:mcp"
        ])));
        assert!(!runs_this_command(arguments(&["-x", "oxleaf:mcp"])));
        assert!(!runs_this_command(arguments(&["--", "oxleaf:mcp"])));
        assert!(runs_this_command(arguments(&[
            "--no-interaction",
            "oxleaf:mcp",
            "--help"
        ])));
        assert!(!runs_this_command(arguments(&[])));
        assert!(!runs_this_command(arguments(&["serve"])));
        assert!(!runs_this_command(arguments(&[
            "oxleaf:token:list",
            "oxleaf:mcp"
        ])));
        assert!(!runs_this_command(arguments(&["oxleaf:mcp:other"])));
    }

    fn logging(env: &[(&str, &str)]) -> Logging {
        Config::from_env(&laravel::config::Env::from_iter(env.iter().copied())).logging
    }

    #[test]
    fn only_a_channel_on_standard_output_counts_as_logging_to_it() {
        assert!(!logs_to_stdout(&logging(&[])));
        assert!(!logs_to_stdout(&logging(&[(
            "LOG_CHANNEL",
            "stderr,daily"
        )])));
        assert!(logs_to_stdout(&logging(&[("LOG_CHANNEL", "stdout")])));
        assert!(logs_to_stdout(&logging(&[("LOG_CHANNEL", "daily,stdout")])));
    }

    #[laravel::test]
    async fn the_first_future_to_finish_wins() {
        let ready = first(async { 1 }, std::future::pending::<()>()).await;
        assert!(matches!(ready, Either::Left(1)));
        let ready = first(std::future::pending::<()>(), async { 2 }).await;
        assert!(matches!(ready, Either::Right(2)));
    }

    #[laravel::test]
    async fn a_written_answer_wakes_the_command_once_and_stays_answered() {
        let invalid = TokenInvalid::default();
        assert!(!invalid.was_answered());
        invalid.mark();
        invalid.answered().await;
        invalid.answered().await;
        assert!(invalid.was_answered());
    }
}

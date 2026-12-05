//! A fixture app's binary, run against a test's app (docs/spec/harness.md 4.3 rule 6):
//! `app.bin("starter").args(&[…]).run().await`.
//!
//! The binary is `target/<profile>/<app>`, found next to the test executable's directory. It runs
//! with the environment the test's app was built with (its database, asset disk, site origins and
//! keys), `OXLEAF_TEST_MODE=1`, `OXLEAF_TEST_NOW` set to the app clock's now and, for an app built
//! from a fixture, `OXLEAF_FIXTURE` naming it. Its standard streams are pipes, never a terminal.
//!
//! What the kit adds beyond rule 6, so that the binary behaves as an app the kit builds in process
//! (`for_testing`) and its output is only the command's:
//!
//! - the process environment is cleared except `PATH`, `HOME` and `TMPDIR`, so no variable of the
//!   test process (the kit's own `OXLEAF_TEST_DB`, a developer's `DATABASE_URL`) reaches the app;
//! - the in-memory fallbacks of the framework's test configuration (`CACHE_STORE=memory`, …);
//! - `LOG_CHANNEL=daily` under a base path of its own (`APP_BASE_PATH`, a directory below
//!   `target/harness/tmp/` removed after the run), so log lines such as test mode's boot warning
//!   do not mix into standard error;
//! - the working directory is the workspace root, so a path argument such as
//!   `tests/e2e/fixture-ids.json` means what it means in a checkout.
//!
//! `spawn_stdio` (for `oxleaf:mcp`) arrives with the MCP server.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{CommandOutput, TestApp, paths};

/// The variables of the process environment a binary keeps.
const KEPT: [&str; 3] = ["PATH", "HOME", "TMPDIR"];

/// The fallbacks of the framework's test configuration (`Application::for_testing`) that the kit's
/// apps run with, for a binary that is not built for tests.
const TEST_FALLBACKS: [(&str, &str); 11] = [
    ("BCRYPT_ROUNDS", "4"),
    ("BROADCAST_CONNECTION", "discard"),
    ("CACHE_STORE", "memory"),
    ("FEATURE_STORE", "memory"),
    ("INERTIA_SSR", "false"),
    ("MAIL_MAILER", "log"),
    ("OTEL_SDK_DISABLED", "true"),
    ("QUEUE_CONNECTION", "sync"),
    ("SESSION_DRIVER", "memory"),
    ("SMS_SENDER", "log"),
    ("WORKFLOW_STORE", "memory"),
];

/// One run of a fixture app's binary: `TestApp::bin`.
#[must_use = "a binary runs only when `run` is awaited"]
pub struct BinCommand<'a> {
    app: &'a TestApp,
    name: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    stdin: Option<String>,
}

impl<'a> BinCommand<'a> {
    pub(crate) fn new(app: &'a TestApp, name: &str) -> BinCommand<'a> {
        BinCommand {
            app,
            name: name.to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            stdin: None,
        }
    }

    /// Adds arguments after the earlier ones.
    pub fn args(mut self, args: &[&str]) -> Self {
        self.args.extend(args.iter().map(|arg| (*arg).to_owned()));
        self
    }

    /// An environment value for this run; it wins over every other. An empty value counts as
    /// unset for Oxleaf's variables (`env("OXLEAF_TEST_MODE", "")`).
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_owned(), value.to_owned()));
        self
    }

    /// What the binary reads on standard input; without it, standard input is an empty pipe.
    pub fn stdin(mut self, text: &str) -> Self {
        self.stdin = Some(text.to_owned());
        self
    }

    /// Runs the binary to its end and returns its exit code and output. The standard streams are
    /// pipes, never a terminal.
    ///
    /// # Panics
    ///
    /// Panics with `fixture app binary not found: <path>; run: pnpm harness gate build` when the
    /// binary does not exist, and when it cannot be started.
    pub async fn run(self) -> CommandOutput {
        let binary = binary_path(&self.name);
        assert!(
            binary.is_file(),
            "fixture app binary not found: {}; run: pnpm harness gate build",
            binary.display()
        );
        let base = BaseDirectory::create();
        let mut command = Command::new(&binary);
        command
            .args(&self.args)
            .current_dir(paths::workspace_root())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in KEPT {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for (key, value) in self.environment(&base.0) {
            command.env(key, value);
        }
        let stdin = self.stdin.unwrap_or_default();
        let output = tokio::task::spawn_blocking(move || {
            let mut child = command
                .spawn()
                .unwrap_or_else(|error| panic!("{} cannot start: {error}", binary.display()));
            if let Some(mut pipe) = child.stdin.take() {
                // A binary that exits before it reads everything closes the pipe; what it read
                // is what counts.
                let _ = pipe.write_all(stdin.as_bytes());
            }
            child
                .wait_with_output()
                .unwrap_or_else(|error| panic!("{} did not finish: {error}", binary.display()))
        })
        .await
        .unwrap_or_else(|error| panic!("the run of a fixture app binary failed: {error}"));
        drop(base);
        CommandOutput {
            exit_code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// The binary's environment, in order; a later value wins.
    fn environment(&self, base: &Path) -> Vec<(String, String)> {
        let mut environment: Vec<(String, String)> = TEST_FALLBACKS
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        environment.push(("LOG_CHANNEL".to_owned(), "daily".to_owned()));
        environment.extend(self.app.environment().iter().cloned());
        environment.push((
            "APP_BASE_PATH".to_owned(),
            base.to_string_lossy().into_owned(),
        ));
        environment.push(("OXLEAF_TEST_MODE".to_owned(), "1".to_owned()));
        if let Some(now) = self.app.clock_now() {
            environment.push(("OXLEAF_TEST_NOW".to_owned(), crate::action::time_text(now)));
        }
        if let Some(fixture) = self.app.registration_of() {
            environment.push(("OXLEAF_FIXTURE".to_owned(), fixture.name().to_owned()));
        }
        environment.extend(self.env.iter().cloned());
        environment
    }
}

/// `target/<profile>/<app>`: beside the directory of the test executable (`target/<profile>/deps`).
fn binary_path(name: &str) -> PathBuf {
    let executable = std::env::current_exe()
        .unwrap_or_else(|error| panic!("cannot find the test executable: {error}"));
    let directory = executable.parent().unwrap_or_else(|| Path::new("."));
    let profile = if directory.file_name().is_some_and(|name| name == "deps") {
        directory.parent().unwrap_or(directory)
    } else {
        directory
    };
    profile.join(name)
}

/// The base path of one run: a directory below `target/harness/tmp/` that holds only the
/// `daily` log channel's directory `storage/logs` (the channel complains on standard error when
/// it is missing), removed when the value is dropped.
struct BaseDirectory(PathBuf);

impl BaseDirectory {
    fn create() -> BaseDirectory {
        let path = paths::harness_subdirectory("tmp").join(format!("bin_{}", paths::random_hex()));
        let logs = path.join("storage").join("logs");
        std::fs::create_dir_all(&logs)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", logs.display()));
        BaseDirectory(path)
    }
}

impl Drop for BaseDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

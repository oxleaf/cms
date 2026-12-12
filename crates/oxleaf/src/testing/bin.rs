//! A fixture app's binary, run against a test's app: `app.bin("starter").args(&[…]).run().await`.
//!
//! The binary is `target/<profile>/<app>`, found next to the test executable's directory. It runs
//! with the environment the test's app was built with (its database, asset disk, site origins and
//! keys), `OXLEAF_TEST_MODE=1`, `OXLEAF_TEST_NOW` set to the app clock's now and, for an app built
//! from a fixture, `OXLEAF_FIXTURE` naming it. Its standard streams are pipes, never a terminal.
//!
//! What the kit adds, so that the binary behaves as an app the kit builds in process
//! (`for_testing`) and its output is only the command's:
//!
//! - the process environment is cleared except `PATH`, `HOME` and `TMPDIR`, so no variable of the
//!   test process (the kit's own `OXLEAF_TEST_DB`, a developer's `DATABASE_URL`) reaches the app;
//! - the in-memory fallbacks of the framework's test configuration (`CACHE_STORE=memory`, …);
//! - `LOG_CHANNEL=daily` under a base path of its own (`APP_BASE_PATH`, a directory below
//!   `target/harness/tmp/` removed after the run), so log lines such as test mode's boot warning
//!   do not mix into standard error; the base path holds a copy of the app's views, so a renderer
//!   that checks its views at boot finds them;
//! - the working directory is the workspace root, so a path argument such as
//!   `tests/e2e/fixture-ids.json` means what it means in a checkout, unless the test names another
//!   with [`current_dir`](BinCommand::current_dir).
//!
//! [`spawn_stdio`](BinCommand::spawn_stdio) starts the binary for a conversation over its
//! standard streams, as an agent talks to `oxleaf:mcp`: a [`StdioProcess`] writes lines, reads
//! lines with a timeout, closes standard input and waits for the exit code. Standard error is
//! collected on the side.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::sync::mpsc;

use super::{CommandOutput, TestApp, paths};

/// How long [`StdioProcess::wait`] waits for the process to exit before it kills it.
const WAIT_LIMIT: Duration = Duration::from_secs(60);

/// The variables of the process environment a binary keeps.
const KEPT: [&str; 3] = ["PATH", "HOME", "TMPDIR"];

/// The fallbacks of the framework's test configuration (`Application::for_testing`) that the kit's
/// apps run with, for a binary that is not built for tests.
const TEST_FALLBACKS: [(&str, &str); 11] = [
    ("BCRYPT_ROUNDS", "4"),
    ("BROADCAST_CONNECTION", "discard"),
    ("CACHE_STORE", "memory"),
    ("FEATURE_STORE", "memory"),
    crate::render::SSR_TEST_FALLBACK,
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
    unset: Vec<String>,
    stdin: Option<String>,
    current_dir: Option<PathBuf>,
    production: bool,
}

impl<'a> BinCommand<'a> {
    pub(crate) fn new(app: &'a TestApp, name: &str) -> BinCommand<'a> {
        BinCommand {
            app,
            name: name.to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            unset: Vec::new(),
            stdin: None,
            current_dir: None,
            production: false,
        }
    }

    /// Runs the app's production shape instead: the binary built without the cargo feature
    /// `testing` that `pnpm harness fixture production <app>` keeps at
    /// `target/harness/production/<app>`. It gets the same environment.
    pub fn production(mut self) -> Self {
        self.production = true;
        self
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

    /// Leaves a variable out of the binary's environment, also one the kit or the test's app would
    /// set, such as a site's `OXLEAF_SITE_<HANDLE>_URL`; it wins over [`env`](Self::env).
    pub fn unset(mut self, key: &str) -> Self {
        self.unset.push(key.to_owned());
        self
    }

    /// The working directory of the run, such as an empty directory for a command that writes
    /// files relative to it; without it, the workspace root.
    pub fn current_dir(mut self, path: impl AsRef<Path>) -> Self {
        self.current_dir = Some(path.as_ref().to_path_buf());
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
        let base = BaseDirectory::create(&self.name);
        let (binary, mut command) = self.command(&base);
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

    /// Starts the binary for a conversation over its standard streams (`oxleaf:mcp`): the
    /// returned [`StdioProcess`] writes lines to its standard input, reads lines from its standard
    /// output and waits for its exit. The streams are pipes, never a terminal. What was given with
    /// [`stdin`](Self::stdin) is written first.
    ///
    /// # Panics
    ///
    /// As [`run`](Self::run).
    pub async fn spawn_stdio(self) -> StdioProcess {
        let base = BaseDirectory::create(&self.name);
        let (binary, mut command) = self.command(&base);
        let mut child = command
            .spawn()
            .unwrap_or_else(|error| panic!("{} cannot start: {error}", binary.display()));
        let stdout = child.stdout.take().expect("a piped standard output");
        let stderr = child.stderr.take().expect("a piped standard error");
        let (lines_tx, lines) = mpsc::unbounded_channel();
        let transcript = Arc::new(Mutex::new(String::new()));
        let stdout_reader = {
            let transcript = Arc::clone(&transcript);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                while matches!(reader.read_line(&mut line), Ok(read) if read > 0) {
                    lock(&transcript).push_str(&line);
                    let _ = lines_tx.send(line.trim_end_matches(['\n', '\r']).to_owned());
                    line.clear();
                }
            })
        };
        let errors = Arc::new(Mutex::new(String::new()));
        let stderr_reader = {
            let errors = Arc::clone(&errors);
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = BufReader::new(stderr).read_to_string(&mut text);
                lock(&errors).push_str(&text);
            })
        };
        let mut process = StdioProcess {
            stdin: child.stdin.take(),
            child,
            lines,
            transcript,
            errors,
            readers: vec![stdout_reader, stderr_reader],
            exit_code: None,
            _base: base,
        };
        if let Some(text) = &self.stdin {
            process.write(text.as_bytes().to_vec()).await;
        }
        process
    }

    /// The command that starts the binary with the run's arguments, working directory and
    /// environment, its standard streams piped.
    fn command(&self, base: &BaseDirectory) -> (PathBuf, Command) {
        let binary = if self.production {
            paths::harness_dir().join("production").join(&self.name)
        } else {
            binary_path(&self.name)
        };
        assert!(
            binary.is_file(),
            "fixture app binary not found: {}; run: pnpm harness gate build",
            binary.display()
        );
        let mut command = Command::new(&binary);
        command
            .args(&self.args)
            .current_dir(
                self.current_dir
                    .as_deref()
                    .unwrap_or_else(|| paths::workspace_root()),
            )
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
        for key in &self.unset {
            command.env_remove(key);
        }
        (binary, command)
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

/// A fixture app's binary in conversation over its standard streams: [`BinCommand::spawn_stdio`].
///
/// Standard output is read line by line in the background; [`read_line`](Self::read_line) takes
/// the next line, and [`stdout`](Self::stdout) is everything written so far. Dropping the value
/// kills a process that is still running and removes its base directory.
pub struct StdioProcess {
    child: Child,
    /// `None` once standard input is closed.
    stdin: Option<ChildStdin>,
    /// The lines of standard output not read yet, without their line ends.
    lines: mpsc::UnboundedReceiver<String>,
    /// Everything standard output carried so far.
    transcript: Arc<Mutex<String>>,
    /// Everything standard error carried so far.
    errors: Arc<Mutex<String>>,
    /// The threads that read standard output and standard error; they end with the streams.
    readers: Vec<JoinHandle<()>>,
    exit_code: Option<i32>,
    _base: BaseDirectory,
}

impl StdioProcess {
    /// Writes `line` and a line end to standard input.
    ///
    /// # Panics
    ///
    /// When standard input is closed, or the process stopped reading it.
    pub async fn write_line(&mut self, line: &str) {
        self.write(format!("{line}\n").into_bytes()).await;
    }

    async fn write(&mut self, bytes: Vec<u8>) {
        let mut stdin = self
            .stdin
            .take()
            .expect("standard input is closed; nothing can be written");
        let stdin = tokio::task::spawn_blocking(move || {
            stdin
                .write_all(&bytes)
                .and_then(|()| stdin.flush())
                .map(|()| stdin)
        })
        .await
        .expect("the write to standard input ran")
        .unwrap_or_else(|error| panic!("cannot write to standard input: {error}"));
        self.stdin = Some(stdin);
    }

    /// The next line of standard output, without its line end. `None` when no line arrived
    /// within `timeout`, or standard output ended.
    pub async fn read_line(&mut self, timeout: Duration) -> Option<String> {
        tokio::time::timeout(timeout, self.lines.recv())
            .await
            .ok()
            .flatten()
    }

    /// Closes standard input: the process sees the end of its input.
    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Waits for the process to exit and returns its exit code (-1 when a signal ended it).
    /// Afterwards [`stdout`](Self::stdout) and [`stderr`](Self::stderr) hold everything the
    /// process wrote.
    ///
    /// # Panics
    ///
    /// When the process has not exited within 60 seconds; it is killed first.
    pub async fn wait(&mut self) -> i32 {
        if let Some(code) = self.exit_code {
            return code;
        }
        let child = &mut self.child;
        let exited = tokio::time::timeout(WAIT_LIMIT, async {
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) => tokio::time::sleep(Duration::from_millis(20)).await,
                    Err(error) => panic!("cannot wait for the process: {error}"),
                }
            }
        })
        .await;
        let Ok(status) = exited else {
            let _ = self.child.kill();
            let _ = self.child.wait();
            panic!(
                "the process did not exit within {WAIT_LIMIT:?}; standard error: {}",
                self.stderr()
            );
        };
        self.stdin = None;
        let readers = std::mem::take(&mut self.readers);
        tokio::task::spawn_blocking(move || {
            for reader in readers {
                let _ = reader.join();
            }
        })
        .await
        .expect("the stream readers finished");
        let code = status.code().unwrap_or(-1);
        self.exit_code = Some(code);
        code
    }

    /// Everything standard output carried so far, line ends included.
    #[must_use]
    pub fn stdout(&self) -> String {
        lock(&self.transcript).clone()
    }

    /// Everything standard error carried so far.
    #[must_use]
    pub fn stderr(&self) -> String {
        lock(&self.errors).clone()
    }
}

impl Drop for StdioProcess {
    fn drop(&mut self) {
        self.stdin = None;
        if self.exit_code.is_none() && matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn lock(text: &Mutex<String>) -> std::sync::MutexGuard<'_, String> {
    text.lock().unwrap_or_else(PoisonError::into_inner)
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

/// The base path of one run: a directory below `target/harness/tmp/` that holds the `daily` log
/// channel's directory `storage/logs` (the channel complains on standard error when it is
/// missing) and a copy of the app's views (`fixtures/<app>/resources/views`), which an app whose
/// renderer checks its page views at boot needs; removed when the value is dropped.
struct BaseDirectory(PathBuf);

impl BaseDirectory {
    fn create(app: &str) -> BaseDirectory {
        let path = paths::harness_subdirectory("tmp").join(format!("bin_{}", paths::random_hex()));
        let logs = path.join("storage").join("logs");
        std::fs::create_dir_all(&logs)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", logs.display()));
        paths::copy_app_views(app, &path);
        BaseDirectory(path)
    }
}

impl Drop for BaseDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

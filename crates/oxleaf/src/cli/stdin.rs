//! A command's standard input: the process's, or, while the test kit runs a command in the test's
//! process with `TestApp::command_with_stdin`, the text the test gave.
//!
//! Every `oxleaf:` command reads standard input through this module (`oxleaf:user
//! --password-stdin` and `--input -` of the generated commands), so a command run in a test's
//! process reads what its binary would read from a pipe. A test's app then shows what the command
//! did to the state that lives in memory, per app: the write log and the mailbox
//! (docs/spec/harness.md 4.3).

use std::io::{BufRead as _, IsTerminal as _, Read as _};

#[cfg(feature = "testing")]
tokio::task_local! {
    /// The standard input the test kit gave the command that runs on this task.
    static SCRIPTED: std::sync::Mutex<std::io::Cursor<Vec<u8>>>;
}

/// Whether standard input is a terminal. A scripted input never is: it stands for a pipe.
pub(crate) fn is_terminal() -> bool {
    #[cfg(feature = "testing")]
    {
        if SCRIPTED.try_with(|_| ()).is_ok() {
            return false;
        }
    }
    std::io::stdin().is_terminal()
}

/// Reads one line into `line`, its line ending included, as `BufRead::read_line` does.
pub(crate) fn read_line(line: &mut String) -> std::io::Result<usize> {
    #[cfg(feature = "testing")]
    {
        if let Ok(read) = SCRIPTED.try_with(|input| lock(input).read_line(line)) {
            return read;
        }
    }
    std::io::stdin().lock().read_line(line)
}

/// Reads to the end into `text`, as `Read::read_to_string` does.
pub(crate) fn read_to_string(text: &mut String) -> std::io::Result<usize> {
    #[cfg(feature = "testing")]
    {
        if let Ok(read) = SCRIPTED.try_with(|input| lock(input).read_to_string(text)) {
            return read;
        }
    }
    std::io::stdin().read_to_string(text)
}

/// Runs `command` with `text` as its standard input. The command must run on the calling task,
/// as the framework's in-process command runner does.
#[cfg(feature = "testing")]
pub(crate) async fn scripted<F: Future>(text: &str, command: F) -> F::Output {
    let input = std::sync::Mutex::new(std::io::Cursor::new(text.as_bytes().to_vec()));
    SCRIPTED.scope(input, command).await
}

#[cfg(feature = "testing")]
fn lock(
    input: &std::sync::Mutex<std::io::Cursor<Vec<u8>>>,
) -> std::sync::MutexGuard<'_, std::io::Cursor<Vec<u8>>> {
    input
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[laravel::test]
    async fn a_scripted_input_is_read_in_place_of_the_process_input_and_is_no_terminal() {
        let (terminal, first, rest) = scripted("line one\r\nline two\nend", async {
            let mut first = String::new();
            read_line(&mut first).expect("a line");
            let mut rest = String::new();
            read_to_string(&mut rest).expect("the rest");
            (is_terminal(), first, rest)
        })
        .await;

        assert!(!terminal);
        assert_eq!(first, "line one\r\n");
        assert_eq!(rest, "line two\nend");
    }
}

//! The child process of a command-line conversion with a memory limit.
//!
//! Above two times the limit the allocator refuses an allocation, and the
//! standard library aborts the process. Only a parent can then give the
//! named error, so the `weavon` program runs a conversion with a limit in a
//! child process of itself. The child has the standard input and output of
//! the parent. The parent passes the standard error of the child on, line by
//! line.

use std::io::{self, BufRead, BufReader, IsTerminal, Write};
use std::process::{ChildStderr, Command, ExitStatus, Stdio};
use std::sync::OnceLock;

use weavon::memory::{ALLOCATION_FAILURE, MEMORY_EXIT_CODE, MemoryLimit};

/// The first argument of a child: `weavon __weavon-limited PROGRAM tty|pipe ARGS...`.
const CHILD_ARGUMENT: &str = "__weavon-limited";

/// The standard error that the parent keeps from an allocation failure on.
const HELD_BYTES: usize = 4096;

#[cfg(unix)]
const PARENT_POLL: std::time::Duration = std::time::Duration::from_millis(50);

enum Role {
    /// The `weavon` program, which starts a child for a limit.
    Parent {
        args: Vec<String>,
    },
    Child {
        stderr_terminal: bool,
    },
}

/// No role (a library caller) watches the conversion in its own process.
static ROLE: OnceLock<Role> = OnceLock::new();

/// Sets the role of the `weavon` program from its arguments, and returns the
/// arguments of the conversion: those of a child without the child marker.
pub fn enter(args: Vec<String>) -> Vec<String> {
    let (role, args) = match child_args(&args) {
        Some((stderr_terminal, child_args)) => {
            end_with_parent();
            (Role::Child { stderr_terminal }, child_args)
        }
        None => (Role::Parent { args: args.clone() }, args),
    };
    let _ = ROLE.set(role);
    args
}

/// Reads the arguments of a child: the stderr terminal flag, and the program
/// name with the arguments of the conversion.
fn child_args(args: &[String]) -> Option<(bool, Vec<String>)> {
    let [_, marker, program, stderr, rest @ ..] = args else {
        return None;
    };
    (marker == CHILD_ARGUMENT).then(|| {
        let args = std::iter::once(program).chain(rest).cloned().collect();
        (stderr == "tty", args)
    })
}

/// Bounds the conversion of this process by `limit`. The parent runs the
/// conversion in a child and returns its exit code. A child or a library
/// caller starts the watcher, which writes `report` and ends the process
/// above the limit, and returns `None`.
///
/// # Errors
///
/// The child or the watcher does not start.
pub(crate) fn limit(limit: MemoryLimit, report: String) -> io::Result<Option<i32>> {
    match ROLE.get() {
        Some(Role::Parent { args }) => run_child(args, &report).map(Some),
        Some(Role::Child { .. }) | None => super::watch_with_report(limit, report).map(|()| None),
    }
}

/// Returns `true` when the standard error of the conversion is a terminal:
/// in a child, the standard error of the parent.
pub(crate) fn stderr_is_terminal() -> bool {
    match ROLE.get() {
        Some(Role::Child { stderr_terminal }) => *stderr_terminal,
        _ => io::stderr().is_terminal(),
    }
}

fn run_child(args: &[String], report: &str) -> io::Result<i32> {
    let program = args.first().map_or("weavon", String::as_str);
    let stderr = if io::stderr().is_terminal() {
        "tty"
    } else {
        "pipe"
    };
    let mut child = Command::new(std::env::current_exe()?)
        .args([CHILD_ARGUMENT, program, stderr])
        .args(args.get(1..).unwrap_or_default())
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()?;
    let held = child.stderr.take().map(forward).unwrap_or_default();
    let status = child.wait()?;
    Ok(exit_code(status, &held, report))
}

/// Passes each line of `stderr` on to the standard error of this process,
/// and keeps the lines from the first allocation failure on.
fn forward(stderr: ChildStderr) -> Vec<u8> {
    let mut reader = BufReader::new(stderr);
    let mut out = io::stderr().lock();
    let mut line = Vec::new();
    let mut held = Vec::new();
    while matches!(reader.read_until(b'\n', &mut line), Ok(1..)) {
        if held.is_empty() && !line.starts_with(ALLOCATION_FAILURE.as_bytes()) {
            let _ = out.write_all(&line);
        } else if held.len() < HELD_BYTES {
            held.extend_from_slice(&line);
        }
        line.clear();
    }
    held
}

fn exit_code(status: ExitStatus, held: &[u8], report: &str) -> i32 {
    let mut out = io::stderr();
    if !held.is_empty() && !status.success() {
        let _ = out.write_all(report.as_bytes());
        return MEMORY_EXIT_CODE;
    }
    let _ = out.write_all(held);
    status.code().unwrap_or_else(|| signal_exit_code(status))
}

/// Returns the exit code that a shell gives a process that a signal ended.
#[cfg(unix)]
fn signal_exit_code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    128 + status.signal().unwrap_or(0)
}

#[cfg(not(unix))]
fn signal_exit_code(_: ExitStatus) -> i32 {
    1
}

/// Ends the child when its parent ends, for example by a signal. The
/// operating system then gives the child a new parent.
#[cfg(unix)]
fn end_with_parent() {
    let parent = std::os::unix::process::parent_id();
    let _ = std::thread::Builder::new()
        .name("weavon-parent".into())
        .stack_size(32 << 10)
        .spawn(move || {
            loop {
                std::thread::sleep(PARENT_POLL);
                if std::os::unix::process::parent_id() != parent {
                    std::process::exit(1);
                }
            }
        });
}

/// Windows gives no new parent to a child, and a job object that ends the
/// child with its parent needs `unsafe` code.
#[cfg(not(unix))]
fn end_with_parent() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_gets_the_program_and_the_arguments_without_the_marker() {
        let args = |words: &[&str]| -> Vec<String> {
            words.iter().map(|word| (*word).to_owned()).collect()
        };
        assert_eq!(
            child_args(&args(&[
                "/bin/weavon",
                CHILD_ARGUMENT,
                "pandoc",
                "tty",
                "-t",
                "html"
            ])),
            Some((true, args(&["pandoc", "-t", "html"])))
        );
        assert_eq!(
            child_args(&args(&["/bin/weavon", CHILD_ARGUMENT, "weavon", "pipe"])),
            Some((false, args(&["weavon"])))
        );
        assert_eq!(
            child_args(&args(&["/bin/weavon", "-t", "html", "in.md"])),
            None
        );
    }
}

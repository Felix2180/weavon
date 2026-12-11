//! The child process of a command-line conversion with a memory limit.
//!
//! Above two times the limit the allocator refuses an allocation, and the
//! standard library aborts the process. Only a parent can then give the
//! named error, so the `weavon` program runs a conversion with a limit in a
//! child process of itself. The child has the standard input and output of
//! the parent. The parent passes the standard error of the child on, line by
//! line.
//!
//! Before the child makes an output file or folder, it records the path in
//! a file that the parent names. After a memory stop the parent removes each
//! recorded path, so a stop leaves no partial output.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, Command, ExitStatus, Stdio};
use std::sync::OnceLock;

use weavon::memory::{ALLOCATION_FAILURE, MEMORY_EXIT_CODE, MemoryLimit};

/// The first argument of a child: `weavon __weavon-limited PROGRAM tty|pipe ARGS...`.
/// The marker counts only with [`RECORD_VARIABLE`], so a file with the same
/// name converts as a file.
const CHILD_ARGUMENT: &str = "__weavon-limited";

/// The environment variable that names the record of the output paths.
const RECORD_VARIABLE: &str = "WEAVON_OUTPUT_RECORD";

/// The standard error that the parent keeps from an allocation failure on.
const HELD_BYTES: usize = 4096;

#[cfg(unix)]
const PARENT_POLL: std::time::Duration = std::time::Duration::from_millis(50);

enum Role {
    /// The `weavon` program, which starts a child for a limit.
    Parent { args: Vec<String> },
    Child {
        stderr_terminal: bool,
        record: PathBuf,
    },
}

/// No role (a library caller) watches the conversion in its own process.
static ROLE: OnceLock<Role> = OnceLock::new();

/// Sets the role of the `weavon` program from its arguments, and returns the
/// arguments of the conversion: those of a child without the child marker.
pub fn enter(args: Vec<String>) -> Vec<String> {
    let record = std::env::var_os(RECORD_VARIABLE).map(PathBuf::from);
    let (role, args) = match record.and_then(|record| Some((record, child_args(&args)?))) {
        Some((record, (stderr_terminal, child_args))) => {
            end_with_parent();
            (
                Role::Child {
                    stderr_terminal,
                    record,
                },
                child_args,
            )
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

/// Returns `true` in the child process of a conversion with a limit.
pub(crate) fn in_child() -> bool {
    matches!(ROLE.get(), Some(Role::Child { .. }))
}

/// Returns `true` when the standard error of the conversion is a terminal:
/// in a child, the standard error of the parent.
pub(crate) fn stderr_is_terminal() -> bool {
    match ROLE.get() {
        Some(Role::Child {
            stderr_terminal, ..
        }) => *stderr_terminal,
        _ => io::stderr().is_terminal(),
    }
}

/// Records `path` and each of its folders that does not exist yet. A child
/// calls it before it makes an output file or folder.
pub(crate) fn record_output(path: &Path) {
    let Some(Role::Child { record, .. }) = ROLE.get() else {
        return;
    };
    let Ok(path) = std::path::absolute(path) else {
        return;
    };
    let mut made: Vec<&Path> = path
        .ancestors()
        .filter(|path| fs::symlink_metadata(path).is_err())
        .collect();
    if made.is_empty() {
        // The child replaces an existing file.
        made.push(&path);
    }
    let mut text = String::new();
    for path in made.into_iter().rev() {
        text.push_str(&path.to_string_lossy());
        text.push('\0');
    }
    let _ = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(record)
        .and_then(|mut file| file.write_all(text.as_bytes()));
}

/// Removes each recorded path, the last one first. A folder that still
/// holds a file that the child did not make stays.
fn remove_recorded(record: &Path) {
    let Ok(text) = fs::read_to_string(record) else {
        return;
    };
    for path in text.split('\0').rev().filter(|path| !path.is_empty()) {
        let _ = match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() => fs::remove_dir(path),
            Ok(_) => fs::remove_file(path),
            Err(_) => Ok(()),
        };
    }
}

fn run_child(args: &[String], report: &str) -> io::Result<i32> {
    let program = args.first().map_or("weavon", String::as_str);
    let stderr = if io::stderr().is_terminal() {
        "tty"
    } else {
        "pipe"
    };
    let record = std::env::temp_dir().join(format!(
        "weavon-outputs-{}-{:016x}",
        std::process::id(),
        RandomState::new().hash_one(0_u8)
    ));
    let mut child = Command::new(std::env::current_exe()?)
        .args([CHILD_ARGUMENT, program, stderr])
        .args(args.get(1..).unwrap_or_default())
        .env(RECORD_VARIABLE, &record)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()?;
    let held = child
        .stderr
        .take()
        .map(|stderr| forward(stderr, report))
        .unwrap_or_default();
    let status = child.wait();
    let code = status.map(|status| exit_code(status, &held, report));
    if matches!(code, Ok(MEMORY_EXIT_CODE)) {
        remove_recorded(&record);
    }
    let _ = fs::remove_file(&record);
    code
}

/// Passes each line of `stderr` on to the standard error of this process,
/// and keeps the lines from the first allocation failure or the first line
/// of the report of the watcher on. A filter that writes with the C library
/// of Lua can write after the report, and the parent writes the report last.
fn forward(stderr: ChildStderr, report: &str) -> Vec<u8> {
    let report = report.split_inclusive('\n').next().unwrap_or_default();
    let mut reader = BufReader::new(stderr);
    let mut out = io::stderr().lock();
    let mut line = Vec::new();
    let mut held = Vec::new();
    while matches!(reader.read_until(b'\n', &mut line), Ok(1..)) {
        if held.is_empty()
            && !line.starts_with(ALLOCATION_FAILURE.as_bytes())
            && line != report.as_bytes()
        {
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
    fn a_memory_stop_removes_the_recorded_paths_and_keeps_other_files() {
        let dir = std::env::temp_dir().join(format!("weavon-record-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("kept")).unwrap();
        fs::write(dir.join("kept/old.txt"), "old").unwrap();
        fs::create_dir_all(dir.join("made/sub")).unwrap();
        fs::write(dir.join("made/sub/new.txt"), "new").unwrap();
        fs::write(dir.join("kept/new.txt"), "new").unwrap();
        let record = dir.join("record");
        let paths = [
            "made",
            "made/sub",
            "made/sub/new.txt",
            "kept/new.txt",
            "gone.txt",
        ];
        let text: String = paths
            .iter()
            .map(|path| format!("{}\0", dir.join(path).display()))
            .collect();
        fs::write(&record, text).unwrap();
        remove_recorded(&record);
        assert!(!dir.join("made").exists());
        assert!(!dir.join("kept/new.txt").exists());
        assert!(dir.join("kept/old.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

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

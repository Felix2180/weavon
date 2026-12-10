//! Conversions in child processes of the `weavon` program.
//!
//! A child starts as `weavon __weavon-worker KIND LIMIT`. The parent writes
//! frames to its standard input: one settings frame, then one frame for
//! each job. The child writes one reply frame for each job to its standard
//! output and ends at the end of its input. A frame is a little-endian
//! `u64` length and the payload.
//!
//! The child watches its live heap during each job (see `weavon-cli`). Over
//! the limit it ends with [`MEMORY_EXIT_CODE`]. Over two times the limit its
//! allocator aborts with the message of the standard library on standard
//! error. The parent gives the same error for both.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Instant;

use weavon::memory::{MEMORY_EXIT_CODE, MemoryLimit};

/// The first argument of a child process.
pub const WORKER_ARGUMENT: &str = "__weavon-worker";

/// The memory watch of a child process, which the program gives.
pub trait Guard {
    /// Starts to watch a job.
    fn arm(&self);
    /// Ends the watch before the reply is written. Returns the peak live
    /// heap in bytes, or `None` when the watcher already stops the process.
    fn finish(&self) -> Option<u64>;
    /// Lets the watcher sleep until the next job.
    fn rest(&self);
}

/// The work of one kind of child. It gets the payload of each job and
/// gives the payload of its reply.
pub(crate) trait Job {
    fn run(&mut self, payload: &[u8]) -> Vec<u8>;
}

/// Serves the jobs of a child of `kind` on standard input and standard
/// output until the end of the input.
///
/// # Errors
///
/// An unknown kind, a bad frame, or a read or write error of the streams.
pub fn serve_child(kind: &str, guard: &dyn Guard) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let settings = read_frame(&mut input)?.ok_or_else(|| invalid("no settings frame"))?;
    let mut job: Box<dyn Job> = match kind {
        "mcp" => Box::new(crate::mcp::ChildJob::new(&settings)?),
        _ => return Err(invalid("unknown worker kind")),
    };
    while let Some(payload) = read_frame(&mut input)? {
        guard.arm();
        let reply = job.run(&payload);
        let Some(peak) = guard.finish() else {
            // The watcher ends the process.
            loop {
                std::thread::park();
            }
        };
        let mut frame = Encoder::default();
        frame.u64(peak);
        frame.bytes(&reply);
        write_frame(&mut output, &frame.0)?;
        output.flush()?;
        guard.rest();
    }
    Ok(())
}

/// Where a server runs the conversion of a request.
#[derive(Debug, Clone, Default)]
pub enum Isolation {
    /// In the server process, with the limits of `Limits` only. The library
    /// and its tests use this mode.
    #[default]
    InProcess,
    /// In a child process of `program` (the `weavon` program) that stops
    /// above `limit`.
    Children {
        /// The path of the `weavon` program.
        program: PathBuf,
        /// The memory limit of one child.
        limit: MemoryLimit,
    },
}

/// The end of one job in a child process.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// The child sent the reply of the job.
    Reply(Vec<u8>),
    /// The child stopped at its memory limit.
    MemoryStop,
    /// The deadline passed, and the parent stopped the child.
    TimedOut,
    /// The child did not start, or it ended with no reply.
    Failed(String),
}

/// The bytes of standard error that the parent keeps from a child.
const STDERR_TAIL: usize = 4096;

/// The start of the message of the standard library when an allocation
/// fails, that is, above the ceiling of the allocator.
const ALLOCATION_FAILURE: &str = "memory allocation of";

/// Runs one job in a new child process of `kind` and waits for its end.
/// The parent stops the child when `deadline` passes.
pub(crate) fn run_once(
    program: &Path,
    limit: MemoryLimit,
    kind: &str,
    settings: &[u8],
    job: &[u8],
    deadline: Option<Instant>,
) -> Outcome {
    let spawned = Command::new(program)
        .args([WORKER_ARGUMENT, kind, &limit.bytes().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            return Outcome::Failed(format!("the conversion process did not start: {error}"));
        }
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        let _ = child.wait();
        return Outcome::Failed("the conversion process has no pipes".to_owned());
    };
    let (sender, receiver) = mpsc::channel();
    let reader = thread::spawn(move || {
        let _ = sender.send(read_frame(&mut BufReader::new(stdout)));
    });
    let tail = thread::spawn(move || read_tail(stderr));
    // A child that stops early closes its input, so a write error tells
    // nothing that its exit does not tell.
    let _ = write_frame(&mut stdin, settings)
        .and_then(|()| write_frame(&mut stdin, job))
        .and_then(|()| stdin.flush());
    drop(stdin);
    let received = match deadline {
        Some(deadline) => receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())),
        None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    let timed_out = matches!(received, Err(RecvTimeoutError::Timeout));
    if timed_out {
        let _ = child.kill();
    }
    let status = child.wait();
    let _ = reader.join();
    let stderr = tail.join().unwrap_or_default();
    if timed_out {
        return Outcome::TimedOut;
    }
    let code = status.as_ref().ok().and_then(ExitStatus::code);
    if is_memory_stop(code, &stderr) {
        return Outcome::MemoryStop;
    }
    let frame = received.ok().and_then(Result::ok).flatten();
    match (frame, status) {
        (Some(frame), Ok(status)) if status.success() => {
            let mut fields = Decoder(&frame);
            // The peak live heap comes first.
            match fields.u64().and_then(|_| fields.bytes()) {
                Ok(payload) => Outcome::Reply(payload.to_vec()),
                Err(_) => Outcome::Failed("the conversion process sent a bad reply".to_owned()),
            }
        }
        (_, status) => Outcome::Failed(failure(status, &stderr)),
    }
}

/// Returns `true` when a child that ended with `code` (`None` for an end by
/// a signal) and `stderr` stopped at its memory limit.
fn is_memory_stop(code: Option<i32>, stderr: &[u8]) -> bool {
    code == Some(MEMORY_EXIT_CODE)
        || stderr
            .windows(ALLOCATION_FAILURE.len())
            .any(|window| window == ALLOCATION_FAILURE.as_bytes())
}

/// Returns the error of a child that ended with no reply.
fn failure(status: io::Result<ExitStatus>, stderr: &[u8]) -> String {
    let last_line = String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(str::to_owned);
    let end = match status {
        Ok(status) => status.code().map_or_else(
            || "the conversion process stopped".to_owned(),
            |code| format!("the conversion process ended with code {code}"),
        ),
        Err(error) => format!("the conversion process did not end: {error}"),
    };
    match last_line {
        Some(line) => format!("{end}: {line}"),
        None => end,
    }
}

/// Reads `stream` to its end and returns its last [`STDERR_TAIL`] bytes.
fn read_tail(mut stream: impl Read) -> Vec<u8> {
    let mut tail = Vec::new();
    let mut buffer = [0_u8; 1024];
    while let Ok(read) = stream.read(&mut buffer) {
        if read == 0 {
            break;
        }
        tail.extend_from_slice(&buffer[..read]);
        if tail.len() > 2 * STDERR_TAIL {
            tail.drain(..tail.len() - STDERR_TAIL);
        }
    }
    if tail.len() > STDERR_TAIL {
        tail.drain(..tail.len() - STDERR_TAIL);
    }
    tail
}

/// Writes one frame.
pub(crate) fn write_frame(output: &mut dyn Write, payload: &[u8]) -> io::Result<()> {
    output.write_all(&(payload.len() as u64).to_le_bytes())?;
    output.write_all(payload)
}

/// Reads one frame, or `None` at the end of the input before a frame.
pub(crate) fn read_frame(input: &mut dyn BufRead) -> io::Result<Option<Vec<u8>>> {
    if input.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut length = [0_u8; 8];
    input.read_exact(&mut length)?;
    let length = usize::try_from(u64::from_le_bytes(length))
        .map_err(|_| invalid("a frame is larger than the address space"))?;
    let mut payload = Vec::new();
    input.take(length as u64).read_to_end(&mut payload)?;
    if payload.len() != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(payload))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Writes the fields of a payload.
#[derive(Default)]
pub(crate) struct Encoder(pub(crate) Vec<u8>);

impl Encoder {
    pub(crate) fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.u64(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
    }

    pub(crate) fn str(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }

    pub(crate) fn flag(&mut self, flag: bool) {
        self.u64(u64::from(flag));
    }
}

/// Reads the fields of a payload in the order of the [`Encoder`].
pub(crate) struct Decoder<'a>(pub(crate) &'a [u8]);

impl<'a> Decoder<'a> {
    pub(crate) fn u64(&mut self) -> io::Result<u64> {
        let (head, rest) = self
            .0
            .split_first_chunk::<8>()
            .ok_or_else(|| invalid("a payload ends early"))?;
        self.0 = rest;
        Ok(u64::from_le_bytes(*head))
    }

    pub(crate) fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let length = usize::try_from(self.u64()?).map_err(|_| invalid("a field is too long"))?;
        if length > self.0.len() {
            return Err(invalid("a payload ends early"));
        }
        let (head, rest) = self.0.split_at(length);
        self.0 = rest;
        Ok(head)
    }

    pub(crate) fn str(&mut self) -> io::Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| invalid("a text field is not UTF-8"))
    }

    pub(crate) fn flag(&mut self) -> io::Result<bool> {
        Ok(self.u64()? != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exit_code_and_the_allocation_message_are_memory_stops() {
        assert!(is_memory_stop(Some(MEMORY_EXIT_CODE), b""));
        assert!(is_memory_stop(
            None,
            b"memory allocation of 536870912 bytes failed\n"
        ));
        assert!(!is_memory_stop(Some(62), b"thread panicked"));
        assert!(!is_memory_stop(Some(0), b""));
    }

    #[test]
    fn the_tail_of_standard_error_keeps_the_last_bytes() {
        let mut text = vec![b'a'; 3 * STDERR_TAIL];
        text.extend_from_slice(b"last line");
        let tail = read_tail(text.as_slice());
        assert_eq!(tail.len(), STDERR_TAIL);
        assert!(tail.ends_with(b"last line"));
    }

    #[test]
    fn fields_and_frames_come_back_in_order() {
        let mut encoder = Encoder::default();
        encoder.u64(7);
        encoder.str("ü");
        encoder.flag(true);
        encoder.bytes(&[]);
        let mut stream = Vec::new();
        write_frame(&mut stream, &encoder.0).unwrap();
        write_frame(&mut stream, b"second").unwrap();
        let mut input = stream.as_slice();
        let first = read_frame(&mut input).unwrap().unwrap();
        let mut decoder = Decoder(&first);
        assert_eq!(decoder.u64().unwrap(), 7);
        assert_eq!(decoder.str().unwrap(), "ü");
        assert!(decoder.flag().unwrap());
        assert_eq!(decoder.bytes().unwrap(), b"");
        assert!(decoder.u64().is_err());
        assert_eq!(read_frame(&mut input).unwrap().unwrap(), b"second");
        assert!(read_frame(&mut input).unwrap().is_none());
    }

    #[test]
    fn a_frame_cut_in_two_is_an_error() {
        let mut stream = Vec::new();
        write_frame(&mut stream, b"payload").unwrap();
        stream.truncate(stream.len() - 1);
        assert!(read_frame(&mut stream.as_slice()).is_err());
    }
}

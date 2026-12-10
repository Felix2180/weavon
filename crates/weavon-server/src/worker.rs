//! Conversions in child processes of the `weavon` program.
//!
//! A child starts as `weavon __weavon-worker KIND LIMIT`. The parent writes
//! one settings frame to its standard input, then one frame for each job.
//! The child writes one reply frame for each job to its standard output and
//! ends at the end of its input. A frame is a little-endian `u64` length and
//! the payload.
//!
//! The child watches its live heap during each job (see `weavon-cli`). Over
//! the limit it ends with [`MEMORY_EXIT_CODE`]. Over two times the limit its
//! allocator aborts with the message of the standard library on standard
//! error. The parent gives the same error for both.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use weavon::memory::{ALLOCATION_FAILURE, MEMORY_EXIT_CODE, MemoryLimit};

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
    serve(
        &mut |settings| -> io::Result<Box<dyn Job>> {
            match kind {
                "mcp" => Ok(Box::new(crate::mcp::ChildJob::new(settings)?)),
                "http" => Ok(Box::new(crate::pool::HttpJob::new(settings)?)),
                _ => Err(invalid("unknown worker kind")),
            }
        },
        guard,
    )
}

type NewJob<'a> = dyn FnMut(&[u8]) -> io::Result<Box<dyn Job>> + 'a;

fn serve(new_job: &mut NewJob<'_>, guard: &dyn Guard) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let settings = read_frame(&mut input)?.ok_or_else(|| invalid("no settings frame"))?;
    let mut job = new_job(&settings)?;
    while let Some(payload) = read_frame(&mut input)? {
        guard.arm();
        let reply = job.run(&payload);
        let Some(peak) = guard.finish() else {
            loop {
                // The watcher ends the process.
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Isolation {
    /// In the server process, with the limits of `Limits` only. The library
    /// and its tests use this mode.
    #[default]
    InProcess,
    /// In child processes of this program, the `weavon` program, each with
    /// the memory limit of the server.
    Children(PathBuf),
}

#[derive(Debug)]
pub(crate) enum Outcome {
    Reply { payload: Vec<u8>, peak: u64 },
    MemoryStop,
    Stopped,
    Failed(String),
}

impl Outcome {
    pub(crate) fn keeps_child(&self, max_peak: u64) -> bool {
        matches!(self, Outcome::Reply { peak, .. } if *peak <= max_peak)
    }
}

const STDERR_TAIL: usize = 4096;

const STOP_POLL: Duration = Duration::from_millis(50);

pub(crate) struct Child {
    process: process::Child,
    stdin: Option<ChildStdin>,
    replies: Receiver<io::Result<Option<Vec<u8>>>>,
    tail: Option<JoinHandle<Vec<u8>>>,
}

impl Child {
    pub(crate) fn start(
        program: &Path,
        limit: MemoryLimit,
        kind: &str,
        settings: &[u8],
    ) -> io::Result<Self> {
        let mut process = Command::new(program)
            .args([WORKER_ARGUMENT, kind, &limit.bytes().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (
            process.stdin.take(),
            process.stdout.take(),
            process.stderr.take(),
        ) else {
            let _ = process.kill();
            let _ = process.wait();
            return Err(io::Error::other("the conversion process has no pipes"));
        };
        let (sender, replies) = mpsc::channel();
        thread::Builder::new()
            .name("weavon-child-reply".into())
            .stack_size(64 << 10)
            .spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let frame = read_frame(&mut stdout);
                    let end = !matches!(frame, Ok(Some(_)));
                    if sender.send(frame).is_err() || end {
                        break;
                    }
                }
            })?;
        let tail = thread::Builder::new()
            .name("weavon-child-stderr".into())
            .stack_size(64 << 10)
            .spawn(move || read_tail(stderr))?;
        let mut child = Self {
            process,
            stdin: Some(stdin),
            replies,
            tail: Some(tail),
        };
        child.write(settings)?;
        Ok(child)
    }

    fn write(&mut self, frame: &[u8]) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        write_frame(stdin, frame)?;
        stdin.flush()
    }

    pub(crate) fn run(
        &mut self,
        job: &[u8],
        deadline: Option<Instant>,
        stop: &dyn Fn() -> bool,
    ) -> Outcome {
        // A child that stopped early closed its input, so a write error
        // tells nothing that its exit does not tell.
        let _ = self.write(job);
        let frame = loop {
            let wait = deadline.map_or(STOP_POLL, |deadline| {
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(STOP_POLL)
            });
            match self.replies.recv_timeout(wait) {
                Ok(frame) => break frame.ok().flatten(),
                Err(RecvTimeoutError::Disconnected) => break None,
                Err(RecvTimeoutError::Timeout) => {
                    if stop() || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        let _ = self.end();
                        return Outcome::Stopped;
                    }
                }
            }
        };
        let fields = frame.as_deref().map(|frame| {
            let mut fields = Decoder(frame);
            (fields.u64(), fields.bytes().map(<[u8]>::to_vec))
        });
        match fields {
            Some((Ok(peak), Ok(payload))) => Outcome::Reply { payload, peak },
            Some(_) => {
                let _ = self.end();
                Outcome::Failed("the conversion process sent a bad reply".to_owned())
            }
            None => {
                let (status, stderr) = self.end();
                let code = status.as_ref().ok().and_then(ExitStatus::code);
                if is_memory_stop(code, &stderr) {
                    Outcome::MemoryStop
                } else {
                    Outcome::Failed(failure(status, &stderr))
                }
            }
        }
    }

    fn end(&mut self) -> (io::Result<ExitStatus>, Vec<u8>) {
        drop(self.stdin.take());
        let _ = self.process.kill();
        let status = self.process.wait();
        let stderr = self
            .tail
            .take()
            .and_then(|tail| tail.join().ok())
            .unwrap_or_default();
        (status, stderr)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.tail.is_some() {
            let _ = self.end();
        }
    }
}

pub(crate) fn run_once(
    program: &Path,
    limit: MemoryLimit,
    kind: &str,
    settings: &[u8],
    job: &[u8],
    deadline: Option<Instant>,
) -> Outcome {
    match Child::start(program, limit, kind, settings) {
        Ok(mut child) => child.run(job, deadline, &|| false),
        Err(error) => Outcome::Failed(format!("the conversion process did not start: {error}")),
    }
}

fn is_memory_stop(code: Option<i32>, stderr: &[u8]) -> bool {
    code == Some(MEMORY_EXIT_CODE)
        || stderr
            .windows(ALLOCATION_FAILURE.len())
            .any(|window| window == ALLOCATION_FAILURE.as_bytes())
}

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

pub(crate) fn write_frame(output: &mut dyn Write, payload: &[u8]) -> io::Result<()> {
    output.write_all(&(payload.len() as u64).to_le_bytes())?;
    output.write_all(payload)
}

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

    /// The name of the test that is the child of
    /// `bytes_that_a_job_writes_to_its_standard_streams_do_not_reach_the_parent`.
    /// The parent gives it as the kind, so the test harness of the child
    /// runs only this test.
    const NOISY_CHILD: &str = "a_noisy_child_serves_its_jobs";

    struct Noisy;

    impl Job for Noisy {
        fn run(&mut self, payload: &[u8]) -> Vec<u8> {
            let mut fake = Encoder::default();
            fake.u64(0);
            fake.u64(0);
            fake.u64(0);
            fake.bytes(b"a reply that the job wrote");
            let mut stdout = io::stdout();
            let _ = write_frame(&mut stdout, &fake.0);
            let _ = stdout.write_all(b"printed text\n");
            let _ = stdout.flush();
            let _ = write_frame(&mut io::stderr(), &fake.0);
            payload.to_vec()
        }
    }

    struct Unwatched;

    impl Guard for Unwatched {
        fn arm(&self) {}
        fn finish(&self) -> Option<u64> {
            Some(0)
        }
        fn rest(&self) {}
    }

    #[test]
    fn a_noisy_child_serves_its_jobs() {
        if std::env::args().any(|argument| argument == WORKER_ARGUMENT) {
            let served = serve(&mut |_| Ok(Box::new(Noisy)), &Unwatched);
            process::exit(i32::from(served.is_err()));
        }
    }

    #[test]
    fn bytes_that_a_job_writes_to_its_standard_streams_do_not_reach_the_parent() {
        let program = std::env::current_exe().unwrap();
        let limit = MemoryLimit::from_bytes(1 << 30);
        let mut child = Child::start(&program, limit, NOISY_CHILD, b"").unwrap();
        for job in [b"first job".as_slice(), b"second job", b"third job"] {
            match child.run(job, None, &|| false) {
                Outcome::Reply { payload, .. } => assert_eq!(payload, job),
                other => panic!("{other:?}"),
            }
        }
    }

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

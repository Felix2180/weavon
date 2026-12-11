//! Conversions in child processes of the `weavon` program.
//!
//! A child starts as `weavon __weavon-worker KIND LIMIT`. Its standard input
//! and output are empty, so a filter, a script or a library that writes to
//! them reaches no reader. The parent listens on a loopback port and gives
//! the port and a one-time key in [`CHANNEL_VARIABLE`]. The child connects
//! and sends the key. On that connection the parent writes one settings
//! frame, then one frame for each job, and the child writes one reply frame
//! for each job. A frame is a little-endian `u64` length and the payload.
//! A job and its reply start with the same job number.
//!
//! The child watches its live heap during each job (see `weavon-cli`). Over
//! the limit it ends with [`MEMORY_EXIT_CODE`]. Over two times the limit its
//! allocator aborts with the message of the standard library on standard
//! error. The parent gives the same error for both.

use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use weavon::memory::{ALLOCATION_FAILURE, MEMORY_EXIT_CODE, MemoryLimit};

/// The first argument of a child process.
pub const WORKER_ARGUMENT: &str = "__weavon-worker";

/// Returns `true` when `first`, the first argument, starts a child process.
/// The argument counts only with [`CHANNEL_VARIABLE`], so a file with the
/// same name converts as a file.
#[must_use]
pub fn is_worker_start(first: &str) -> bool {
    first == WORKER_ARGUMENT && std::env::var_os(CHANNEL_VARIABLE).is_some()
}

/// The environment variable that gives a child the loopback port of its
/// parent and the key that the child sends first.
pub const CHANNEL_VARIABLE: &str = "WEAVON_WORKER_CHANNEL";

/// The time that a new child has to connect to its parent.
const CONNECT_TIME: Duration = Duration::from_secs(10);

/// The time that a connection has to send the key.
const KEY_TIME: Duration = Duration::from_secs(1);

const ACCEPT_POLL: Duration = Duration::from_millis(1);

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
    fn run(&mut self, payload: &[u8]) -> Reply;
}

/// The reply of a job.
pub(crate) struct Reply {
    pub(crate) payload: Vec<u8>,
    /// The job passed its deadline or caught a panic, so the child does not
    /// serve another job.
    pub(crate) last: bool,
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
    let channel = connect()?;
    let mut input = BufReader::new(channel.try_clone()?);
    let mut output = BufWriter::new(channel);
    let settings =
        read_frame(&mut input, MAX_SETTINGS)?.ok_or_else(|| invalid("no settings frame"))?;
    let mut job = new_job(&settings)?;
    while let Some(frame) = read_frame(&mut input, u64::MAX)? {
        let mut fields = Decoder(&frame);
        let number = fields.u64()?;
        guard.arm();
        let reply = job.run(fields.0);
        let Some(peak) = guard.finish() else {
            loop {
                // The watcher ends the process.
                std::thread::park();
            }
        };
        write_frame(
            &mut output,
            &[
                &number.to_le_bytes(),
                &peak.to_le_bytes(),
                &u64::from(reply.last).to_le_bytes(),
                &reply.payload,
            ],
        )?;
        output.flush()?;
        guard.rest();
    }
    Ok(())
}

/// The largest settings frame. The settings hold the Lua filters of a
/// server, each of at most 64 KiB.
const MAX_SETTINGS: u64 = 64 << 20;

/// Connects a child to the channel that [`CHANNEL_VARIABLE`] names.
fn connect() -> io::Result<TcpStream> {
    let value = std::env::var(CHANNEL_VARIABLE).map_err(|_| invalid("no channel variable"))?;
    let (port, key) = value
        .split_once(' ')
        .ok_or_else(|| invalid("a bad channel variable"))?;
    let port = port
        .parse::<u16>()
        .map_err(|_| invalid("a bad channel port"))?;
    let mut channel = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    channel.set_nodelay(true)?;
    channel.write_all(key.as_bytes())?;
    Ok(channel)
}

/// Returns a key that only this process knows: two SipHash values with the
/// random keys of a new [`RandomState`].
fn new_key() -> String {
    let state = RandomState::new();
    format!("{:016x}{:016x}", state.hash_one(1_u8), state.hash_one(2_u8))
}

/// Accepts the connection of `process` that sends `key`, and refuses each
/// other connection.
fn accept(
    listener: &TcpListener,
    key: &str,
    process: &mut process::Child,
) -> io::Result<TcpStream> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + CONNECT_TIME;
    loop {
        match listener.accept() {
            Ok((mut channel, _)) => {
                channel.set_nonblocking(false)?;
                channel.set_read_timeout(Some(KEY_TIME))?;
                let mut sent = vec![0_u8; key.len()];
                if channel.read_exact(&mut sent).is_ok() && sent == key.as_bytes() {
                    channel.set_read_timeout(None)?;
                    channel.set_nodelay(true)?;
                    return Ok(channel);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if let Some(status) = process.try_wait()? {
                    return Err(io::Error::other(format!(
                        "the conversion process ended before it connected: {status}"
                    )));
                }
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                thread::sleep(ACCEPT_POLL);
            }
            Err(error) => return Err(error),
        }
    }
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
    Reply {
        payload: Vec<u8>,
        peak: u64,
        last: bool,
    },
    MemoryStop,
    Stopped,
    Failed(String),
}

impl Outcome {
    pub(crate) fn keeps_child(&self, max_peak: u64) -> bool {
        matches!(self, Outcome::Reply { peak, last: false, .. } if *peak <= max_peak)
    }
}

const STDERR_TAIL: usize = 4096;

const STOP_POLL: Duration = Duration::from_millis(50);
/// The time that a child that closed its channel gets to exit, so that its
/// exit code tells why it stopped.
const EXIT_TIME: Duration = Duration::from_secs(1);
const EXIT_POLL: Duration = Duration::from_millis(5);

pub(crate) struct Child {
    process: process::Child,
    channel: Option<BufWriter<TcpStream>>,
    replies: Option<Receiver<io::Result<Option<Vec<u8>>>>>,
    tail: Option<JoinHandle<Vec<u8>>>,
    /// The number of the last job.
    job: u64,
    /// The memory limit of the child in bytes.
    limit: u64,
}

impl Child {
    pub(crate) fn start(
        program: &Path,
        limit: MemoryLimit,
        kind: &str,
        settings: &[u8],
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let key = new_key();
        let port = listener.local_addr()?.port();
        let mut process = Command::new(program)
            .args([WORKER_ARGUMENT, kind, &limit.bytes().to_string()])
            .env(CHANNEL_VARIABLE, format!("{port} {key}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let stderr = process.stderr.take();
        let mut child = Self {
            process,
            channel: None,
            replies: None,
            tail: None,
            job: 0,
            limit: limit.bytes(),
        };
        let stderr =
            stderr.ok_or_else(|| io::Error::other("the conversion process has no pipe"))?;
        child.tail = Some(
            thread::Builder::new()
                .name("weavon-child-stderr".into())
                .stack_size(64 << 10)
                .spawn(move || read_tail(stderr))?,
        );
        let channel = accept(&listener, &key, &mut child.process)?;
        drop(listener);
        let mut reader = BufReader::new(channel.try_clone()?);
        // The child cannot hold a larger reply.
        let max_reply = limit.ceiling();
        let (sender, replies) = mpsc::channel();
        thread::Builder::new()
            .name("weavon-child-reply".into())
            .stack_size(64 << 10)
            .spawn(move || {
                loop {
                    let frame = read_frame(&mut reader, max_reply);
                    let end = !matches!(frame, Ok(Some(_)));
                    if sender.send(frame).is_err() || end {
                        break;
                    }
                }
            })?;
        child.replies = Some(replies);
        child.channel = Some(BufWriter::new(channel));
        child.write(&[settings])?;
        Ok(child)
    }

    fn write(&mut self, parts: &[&[u8]]) -> io::Result<()> {
        let channel = self
            .channel
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        write_frame(channel, parts)?;
        channel.flush()
    }

    /// Runs the job with the payload `job`, in parts, so that a caller
    /// does not copy a large part into one buffer.
    pub(crate) fn run(
        &mut self,
        job: &[&[u8]],
        deadline: Option<Instant>,
        stop: &dyn Fn() -> bool,
    ) -> Outcome {
        // The child cannot hold a job that is larger than its limit.
        if job.iter().map(|part| part.len() as u64).sum::<u64>() > self.limit {
            return Outcome::MemoryStop;
        }
        self.job += 1;
        let number = self.job.to_le_bytes();
        let mut parts = vec![number.as_slice()];
        parts.extend_from_slice(job);
        // A child that stopped early closed its channel, so a write error
        // tells nothing that its exit does not tell.
        let _ = self.write(&parts);
        let Some(replies) = &self.replies else {
            return Outcome::Failed("the conversion process has no channel".to_owned());
        };
        let frame = loop {
            let wait = deadline.map_or(STOP_POLL, |deadline| {
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(STOP_POLL)
            });
            match replies.recv_timeout(wait) {
                Ok(frame) => break frame.ok().flatten(),
                Err(RecvTimeoutError::Disconnected) => break None,
                Err(RecvTimeoutError::Timeout) => {
                    if stop() || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        let _ = self.end(Duration::ZERO);
                        return Outcome::Stopped;
                    }
                }
            }
        };
        match frame.map(split_reply) {
            Some(Some((number, peak, last, payload))) if number == self.job => Outcome::Reply {
                payload,
                peak,
                last,
            },
            Some(_) => {
                let _ = self.end(Duration::ZERO);
                Outcome::Failed("the conversion process sent a bad reply".to_owned())
            }
            None => {
                let (status, stderr) = self.end(EXIT_TIME);
                let code = status.as_ref().ok().and_then(ExitStatus::code);
                if is_memory_stop(code, &stderr) {
                    Outcome::MemoryStop
                } else {
                    Outcome::Failed(failure(status, &stderr))
                }
            }
        }
    }

    /// Closes the channel, waits up to `grace` for the child to exit, and
    /// kills it when it still runs.
    fn end(&mut self, grace: Duration) -> (io::Result<ExitStatus>, Vec<u8>) {
        drop(self.channel.take());
        let until = Instant::now() + grace;
        while matches!(self.process.try_wait(), Ok(None)) && Instant::now() < until {
            thread::sleep(EXIT_POLL);
        }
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
        if matches!(self.process.try_wait(), Ok(None)) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

pub(crate) fn run_once(
    program: &Path,
    limit: MemoryLimit,
    kind: &str,
    settings: &[u8],
    job: &[&[u8]],
    deadline: Option<Instant>,
) -> Outcome {
    match Child::start(program, limit, kind, settings) {
        Ok(mut child) => child.run(job, deadline, &|| false),
        Err(error) => Outcome::Failed(format!("the conversion process did not start: {error}")),
    }
}

/// Splits a reply frame into the job number, the peak, the last flag and
/// the payload.
fn split_reply(mut frame: Vec<u8>) -> Option<(u64, u64, bool, Vec<u8>)> {
    let mut fields = Decoder(&frame);
    let number = fields.u64().ok()?;
    let peak = fields.u64().ok()?;
    let last = fields.flag().ok()?;
    frame.drain(..24);
    Some((number, peak, last, frame))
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

/// Writes one frame with the payload `parts`.
pub(crate) fn write_frame(output: &mut dyn Write, parts: &[&[u8]]) -> io::Result<()> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    output.write_all(&(length as u64).to_le_bytes())?;
    parts.iter().try_for_each(|part| output.write_all(part))
}

/// Reads one frame of at most `max` bytes, or `None` at the end of `input`.
pub(crate) fn read_frame(input: &mut dyn BufRead, max: u64) -> io::Result<Option<Vec<u8>>> {
    if input.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut length = [0_u8; 8];
    input.read_exact(&mut length)?;
    let length = u64::from_le_bytes(length);
    if length > max {
        return Err(invalid("a frame is larger than its limit"));
    }
    let length =
        usize::try_from(length).map_err(|_| invalid("a frame is larger than the address space"))?;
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
        fn run(&mut self, payload: &[u8]) -> Reply {
            let mut fake = Encoder::default();
            fake.u64(0);
            fake.u64(0);
            fake.u64(0);
            fake.bytes(b"a reply that the job wrote");
            let mut stdout = io::stdout();
            let _ = write_frame(&mut stdout, &[&fake.0]);
            let _ = stdout.write_all(b"printed text\n");
            let _ = stdout.flush();
            let _ = write_frame(&mut io::stderr(), &[&fake.0]);
            Reply {
                payload: payload.to_vec(),
                last: false,
            }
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
            match child.run(&[job], None, &|| false) {
                Outcome::Reply { payload, .. } => assert_eq!(payload, job),
                other => panic!("{other:?}"),
            }
        }
    }

    /// The name of the test that is the child of
    /// `a_child_that_closes_its_channel_before_its_exit_gets_time_to_exit`.
    const SLOW_EXIT_CHILD: &str = "a_slow_exit_child_closes_its_channel";

    #[test]
    fn a_slow_exit_child_closes_its_channel() {
        if std::env::args().any(|argument| argument == WORKER_ARGUMENT) {
            let mut channel = BufReader::new(connect().unwrap());
            let _settings = read_frame(&mut channel, MAX_SETTINGS);
            let _job = read_frame(&mut channel, MAX_SETTINGS);
            drop(channel);
            thread::sleep(Duration::from_millis(200));
            process::exit(MEMORY_EXIT_CODE);
        }
    }

    #[test]
    fn a_child_that_closes_its_channel_before_its_exit_gets_time_to_exit() {
        let program = std::env::current_exe().unwrap();
        let limit = MemoryLimit::from_bytes(1 << 30);
        let mut child = Child::start(&program, limit, SLOW_EXIT_CHILD, b"").unwrap();
        let outcome = child.run(&[b"job"], None, &|| false);
        assert!(matches!(outcome, Outcome::MemoryStop), "{outcome:?}");
    }

    /// The state of a child when the thread that reads its standard error
    /// does not start.
    #[cfg(unix)]
    #[test]
    fn a_child_with_only_its_process_ends_the_process_when_it_drops() {
        let process = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let id = process.id().to_string();
        drop(Child {
            process,
            channel: None,
            replies: None,
            tail: None,
            job: 0,
            limit: 0,
        });
        let exists = Command::new("kill")
            .args(["-0", &id])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!exists, "the process {id} still exists");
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
        write_frame(&mut stream, &[&encoder.0]).unwrap();
        write_frame(&mut stream, &[b"sec", b"ond"]).unwrap();
        let mut input = stream.as_slice();
        let first = read_frame(&mut input, u64::MAX).unwrap().unwrap();
        let mut decoder = Decoder(&first);
        assert_eq!(decoder.u64().unwrap(), 7);
        assert_eq!(decoder.str().unwrap(), "ü");
        assert!(decoder.flag().unwrap());
        assert_eq!(decoder.bytes().unwrap(), b"");
        assert!(decoder.u64().is_err());
        assert_eq!(read_frame(&mut input, 6).unwrap().unwrap(), b"second");
        assert!(read_frame(&mut input, 6).unwrap().is_none());
    }

    #[test]
    fn a_frame_cut_in_two_is_an_error() {
        let mut stream = Vec::new();
        write_frame(&mut stream, &[b"payload"]).unwrap();
        assert!(read_frame(&mut stream.as_slice(), 6).is_err());
        stream.truncate(stream.len() - 1);
        assert!(read_frame(&mut stream.as_slice(), u64::MAX).is_err());
    }
}

//! Conversions in child processes of the `weavon` program.
//!
//! A child starts as `weavon __weavon-worker KIND LIMIT`. The parent writes
//! frames to its standard input: one settings frame, then one frame for
//! each job. The child writes one reply frame for each job to its standard
//! output and ends at the end of its input. A frame is a little-endian
//! `u64` length and the payload.
//!
//! The child watches its live heap during each job (see `weavon-cli`). Over
//! the limit it ends with
//! [`MEMORY_EXIT_CODE`](weavon::memory::MEMORY_EXIT_CODE). Over two times
//! the limit its allocator aborts with the message of the standard library
//! on standard error. The parent gives the same error for both.

use std::io::{self, BufRead, Read, Write};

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

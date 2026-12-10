//! The memory limit of the `weavon` program: the counting allocator and the
//! watcher thread.
//!
//! The allocator counts the live heap of the process. A conversion for a
//! different party runs in a child process with one allocating thread, and
//! the watcher stops the process with [`MEMORY_EXIT_CODE`] when the live heap
//! passes the limit. The allocator refuses an allocation above two times
//! the limit, so an allocation that is faster than the watcher aborts the
//! process. The parent gives the same error for the abort.

pub(crate) mod rts;

use std::alloc::System;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::Duration;

use cap::Cap;
use weavon::memory::{LimitOptions, MEMORY_EXIT_CODE, MemoryLimit};

#[global_allocator]
static ALLOCATOR: Cap<System> = Cap::new(System, usize::MAX);

/// The time between two reads of the live heap during a conversion.
const PERIOD: Duration = Duration::from_millis(1);

const IDLE: u8 = 0;
const WATCHING: u8 = 1;
const WRITING: u8 = 2;
const STOPPED: u8 = 3;

/// Returns the live heap of the process in bytes.
pub fn live_bytes() -> usize {
    ALLOCATOR.allocated()
}

/// What the watcher does before it stops the process.
pub enum OnStop {
    /// Nothing. The exit code tells the parent.
    Exit,
    /// Writes these bytes to standard error. They are ready before the
    /// conversion starts, so the watcher does not allocate.
    Report(Box<[u8]>),
}

struct State {
    /// `IDLE`, `WATCHING`, `WRITING` or `STOPPED`.
    phase: AtomicU8,
    /// The largest live heap that the watcher read since [`Watcher::arm`].
    peak: AtomicUsize,
    limit: usize,
}

/// The thread that stops the process when the live heap of a conversion
/// passes the limit. It reads the heap only between [`Watcher::arm`] and
/// [`Watcher::finish`], and sleeps at other times.
pub struct Watcher {
    state: Arc<State>,
    thread: Thread,
}

impl Watcher {
    /// Sets the ceiling of the allocator to two times `limit` and starts the
    /// watcher thread.
    ///
    /// # Errors
    ///
    /// The thread does not start, or the live heap is already above the ceiling.
    pub fn start(limit: MemoryLimit, on_stop: OnStop) -> io::Result<Self> {
        let limit_bytes = usize::try_from(limit.bytes()).unwrap_or(usize::MAX);
        let ceiling = usize::try_from(limit.ceiling()).unwrap_or(usize::MAX);
        ALLOCATOR
            .set_limit(ceiling)
            .map_err(|()| io::Error::other("the live heap is above the memory limit"))?;
        let state = Arc::new(State {
            phase: AtomicU8::new(IDLE),
            peak: AtomicUsize::new(0),
            limit: limit_bytes,
        });
        let watched = Arc::clone(&state);
        let handle = thread::Builder::new()
            .name("weavon-memory".into())
            .stack_size(64 << 10)
            .spawn(move || watch(&watched, &on_stop))?;
        Ok(Self {
            state,
            thread: handle.thread().clone(),
        })
    }

    /// Starts to watch a conversion.
    pub fn arm(&self) {
        self.state.peak.store(live_bytes(), Ordering::Relaxed);
        self.state.phase.store(WATCHING, Ordering::Release);
        self.thread.unpark();
    }

    /// Ends the watch before the conversion writes its result, so that the
    /// watcher cannot stop the process in the middle of the write. Returns
    /// the peak live heap, or `None` when the watcher already stops the
    /// process.
    pub fn finish(&self) -> Option<usize> {
        match self.state.phase.compare_exchange(
            WATCHING,
            WRITING,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) | Err(WRITING) => {}
            Err(_) => return None,
        }
        let live = live_bytes();
        Some(self.state.peak.fetch_max(live, Ordering::Relaxed).max(live))
    }

    /// Lets the watcher sleep until the next [`Watcher::arm`].
    pub fn rest(&self) {
        self.state.phase.store(IDLE, Ordering::Release);
    }
}

fn watch(state: &State, on_stop: &OnStop) {
    loop {
        if state.phase.load(Ordering::Acquire) != WATCHING {
            thread::park();
            continue;
        }
        let live = live_bytes();
        state.peak.fetch_max(live, Ordering::Relaxed);
        if live > state.limit
            && state
                .phase
                .compare_exchange(WATCHING, STOPPED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            if let OnStop::Report(bytes) = on_stop {
                let _ = io::stderr().write_all(bytes);
            }
            std::process::exit(MEMORY_EXIT_CODE);
        }
        thread::sleep(PERIOD);
    }
}

/// The watch of a command-line conversion with `--max-memory`.
static CONVERSION: OnceLock<Watcher> = OnceLock::new();

/// Starts to watch the conversion of this process when `limit` is given.
/// Above the limit, the watcher writes the error and ends the process with
/// [`MEMORY_EXIT_CODE`].
///
/// # Errors
///
/// The watcher thread does not start.
pub(crate) fn watch_conversion(limit: Option<MemoryLimit>) -> weavon::Result<()> {
    let Some(limit) = limit else {
        return Ok(());
    };
    let mut report = limit.message(LimitOptions::Memory);
    report.push('\n');
    watch_with_report(limit, report)
        .map_err(|error| crate::app_err_fmt(format_args!("--max-memory: {error}")))
}

/// Starts to watch the conversion of this process. Above `limit`, the
/// watcher writes `report` to the standard error and ends the process with
/// [`MEMORY_EXIT_CODE`].
///
/// # Errors
///
/// The watcher thread does not start.
pub(crate) fn watch_with_report(limit: MemoryLimit, report: String) -> io::Result<()> {
    let watcher = Watcher::start(limit, OnStop::Report(report.into_bytes().into()))?;
    watcher.arm();
    let _ = CONVERSION.set(watcher);
    Ok(())
}

/// Ends the watch of the conversion before the first byte of its output,
/// so that a stop does not leave a partial output file. When the watcher
/// already stops the process, this call does not return.
pub(crate) fn before_output() {
    if let Some(watcher) = CONVERSION.get()
        && watcher.finish().is_none()
    {
        loop {
            thread::park();
        }
    }
}

/// Returns the isolation that runs each conversion of a server in a child
/// process of this program.
///
/// # Errors
///
/// The path of this program is not known.
#[cfg(feature = "server")]
pub(crate) fn children() -> weavon::Result<weavon_server::worker::Isolation> {
    std::env::current_exe()
        .map(weavon_server::worker::Isolation::Children)
        .map_err(|error| {
            crate::app_err_fmt(format_args!(
                "the path of this program is not known: {error}"
            ))
        })
}

/// Serves the jobs of a child process (`weavon __weavon-worker KIND LIMIT`)
/// under the watcher, and returns the exit code.
#[cfg(feature = "server")]
pub(crate) fn serve_child(arguments: &[String]) -> i32 {
    let [kind, limit] = arguments else {
        let _ = writeln!(io::stderr(), "weavon: a worker needs a kind and a limit");
        return 2;
    };
    let Ok(limit) = limit.parse::<u64>() else {
        let _ = writeln!(
            io::stderr(),
            "weavon: the limit of a worker is not a number"
        );
        return 2;
    };
    let served = Watcher::start(MemoryLimit::from_bytes(limit), OnStop::Exit)
        .and_then(|watcher| weavon_server::worker::serve_child(kind, &watcher));
    match served {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(io::stderr(), "weavon: worker: {error}");
            1
        }
    }
}

#[cfg(feature = "server")]
impl weavon_server::worker::Guard for Watcher {
    fn arm(&self) {
        Watcher::arm(self);
    }

    fn finish(&self) -> Option<u64> {
        Watcher::finish(self).map(|peak| peak as u64)
    }

    fn rest(&self) {
        Watcher::rest(self);
    }
}

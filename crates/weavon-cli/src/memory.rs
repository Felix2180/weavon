//! The memory limit of the `weavon` program, with the counting allocator and
//! the watcher thread.

pub mod child;
pub(crate) mod rts;

use std::alloc::System;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::Duration;

use cap::Cap;
use weavon::memory::{LimitOptions, MEMORY_EXIT_CODE, MemoryLimit, STOP_MARK};

#[global_allocator]
static ALLOCATOR: Cap<System> = Cap::new(System, usize::MAX);

const PERIOD: Duration = Duration::from_millis(1);

const IDLE: u8 = 0;
const WATCHING: u8 = 1;
const WRITING: u8 = 2;
const STOPPED: u8 = 3;

/// Returns the live heap of the process in bytes, or `usize::MAX` when the
/// count of the allocator is above its ceiling. The allocator takes the size
/// of a request from its count of free bytes before it checks the result,
/// so while it refuses a request on one thread, an allocation on a second
/// thread can pass the ceiling and leave the count below zero.
pub fn live_bytes() -> usize {
    ALLOCATOR
        .limit()
        .checked_sub(ALLOCATOR.remaining())
        .unwrap_or(usize::MAX)
}

/// What the watcher writes to standard error before it stops the process.
#[non_exhaustive]
pub enum OnStop {
    /// [`STOP_MARK`], for the parent process.
    Mark,
    /// These bytes, for the user.
    Report(Box<[u8]>),
}

struct State {
    phase: AtomicU8,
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
        ALLOCATOR.set_limit(ceiling).map_err(|()| {
            io::Error::new(
                io::ErrorKind::OutOfMemory,
                "the live heap is above the memory limit",
            )
        })?;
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
            let bytes: &[u8] = match on_stop {
                OnStop::Mark => STOP_MARK,
                OnStop::Report(bytes) => bytes,
            };
            let _ = io::stderr().write_all(bytes);
            std::process::exit(MEMORY_EXIT_CODE);
        }
        thread::sleep(PERIOD);
    }
}

static PROCESS_WATCHER: OnceLock<Watcher> = OnceLock::new();

pub(crate) fn limit_conversion(limit: Option<MemoryLimit>) -> weavon::Result<Option<i32>> {
    let Some(limit) = limit else {
        return Ok(None);
    };
    let mut report = limit.message(LimitOptions::Memory);
    report.push('\n');
    match child::limit(limit, report.clone()) {
        Err(error) if error.kind() == io::ErrorKind::OutOfMemory => {
            let _ = io::stderr().write_all(report.as_bytes());
            Ok(Some(MEMORY_EXIT_CODE))
        }
        result => result.map_err(|error| crate::app_err_fmt(format_args!("--max-memory: {error}"))),
    }
}

pub(crate) fn start_watch(limit: MemoryLimit, on_stop: OnStop) -> io::Result<()> {
    let watcher = Watcher::start(limit, on_stop)?;
    watcher.arm();
    let _ = PROCESS_WATCHER.set(watcher);
    Ok(())
}

pub(crate) fn end_watch_before_output() {
    if let Some(watcher) = PROCESS_WATCHER.get()
        && watcher.finish().is_none()
    {
        loop {
            thread::park();
        }
    }
}

/// Returns the path that starts a new process of this program. On Linux it
/// is `/proc/self/exe`, which names the running program also after an
/// upgrade moves or replaces its file.
pub(crate) fn this_program() -> io::Result<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let running = std::path::Path::new("/proc/self/exe");
        if running.exists() {
            return Ok(running.to_path_buf());
        }
    }
    std::env::current_exe()
}

#[cfg(feature = "server")]
pub(crate) fn child_isolation() -> weavon::Result<weavon_server::worker::Isolation> {
    this_program()
        .map(weavon_server::worker::Isolation::Children)
        .map_err(|error| {
            crate::app_err_fmt(format_args!(
                "the path of this program is not known: {error}"
            ))
        })
}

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
    let served = Watcher::start(MemoryLimit::from_bytes(limit), OnStop::Mark)
        .and_then(|watcher| weavon_server::worker::serve_child(kind, &watcher));
    match served {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::OutOfMemory => MEMORY_EXIT_CODE,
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

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use weavon_core::{CancelToken, CompatMode, Error, Result};

use crate::channel::{self, Receiver, RecvTimeoutError, Sender as SyncSender, TrySendError};

use crate::http::{Deadline, ReadError, Request, RequestReader, Response, write_response};
use crate::metrics::{self, ActiveJobs, ServerMetrics};
use crate::routes::{self, Scope};
use crate::{ServerConfig, ServerLimits, v1};

const CONNECTION_WORKERS: usize = 64;
const MIN_WRITE_TIME: Duration = Duration::from_secs(5);
const CONVERSION_WORKERS: usize = 4;
const WRITE_GRACE: Duration = Duration::from_millis(100);
const ACCEPT_INTERVAL: Duration = Duration::from_millis(5);
const MAX_PREPARATION_WAIT: Duration = Duration::from_secs(5);
/// The largest number of requests on one persistent connection (`I-SERVER-02`).
const MAX_REQUESTS_PER_CONNECTION: usize = 64;
/// The longest wait for a next request on a persistent connection. The
/// request timeout of the server also limits it.
const KEEP_ALIVE_IDLE: Duration = Duration::from_secs(5);
/// The largest number of persistent connections that keep a connection
/// worker for a next request. Each other response closes its connection.
const MAX_KEEP_ALIVE: usize = CONNECTION_WORKERS / 4;
/// A response keeps its connection open only while fewer connections than
/// this have a connection worker.
const MAX_ACTIVE_FOR_KEEP_ALIVE: usize = CONNECTION_WORKERS / 2;
/// The longest time from the accept to the last response of a persistent
/// connection, when the request timeout is shorter.
const MIN_CONNECTION_LIFETIME: Duration = Duration::from_secs(30);

/// A listening server that stops and joins its workers on shutdown or drop.
pub struct ServerHandle {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    task: Option<JoinHandle<io::Result<()>>>,
}

impl ServerHandle {
    /// Returns the address on which the server listens.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops accepting connections and waits for accepted requests to finish.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.join()
    }

    fn join(&mut self) -> io::Result<()> {
        self.stop.store(true, Ordering::Release);
        if let Some(task) = self.task.take() {
            task.thread().unpark();
            task.join()
                .map_err(|_| io::Error::other("The server thread stopped unexpectedly."))??;
        }
        Ok(())
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        let _ = self.join();
    }
}

/// Starts a server in the background with the default resource limits.
pub fn bind_server(config: &ServerConfig) -> io::Result<ServerHandle> {
    bind_server_with_limits(config, ServerLimits::default())
}

/// Starts a server in the background with the specified resource limits.
pub fn bind_server_with_limits(
    config: &ServerConfig,
    limits: ServerLimits,
) -> io::Result<ServerHandle> {
    let listener = listen(config)?;
    let addr = listener.local_addr()?;
    let timeout = Duration::from_secs(config.timeout_secs);
    let service = Service::new(limits, timeout, config)?;
    let stop = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&stop);
    let task = thread::Builder::new()
        .name("weavon-server".into())
        .spawn(move || service.accept(listener, timeout, &signal))?;
    Ok(ServerHandle {
        addr,
        stop,
        task: Some(task),
    })
}

/// Listens for HTTP requests and writes the startup line to standard error.
///
/// Returns if the listener or a server setup operation fails.
pub fn run_server(config: &ServerConfig) -> Result<()> {
    run(config).map_err(|error| Error::App(error.to_string().into()))
}

fn run(config: &ServerConfig) -> io::Result<()> {
    let listener = listen(config)?;
    let timeout = Duration::from_secs(config.timeout_secs);
    let service = Service::new(ServerLimits::default(), timeout, config)?;
    {
        let mut stderr = io::stderr().lock();
        let address = listener.local_addr()?;
        // Pandoc names only the port. Native mode also names the address,
        // because it does not listen on each network interface.
        if config.compat.is_native() {
            writeln!(stderr, "Starting server on {address}...")?;
        } else {
            writeln!(stderr, "Starting server on port {}...", address.port())?;
        }
        stderr.flush()?;
    }
    service.accept(listener, timeout, &AtomicBool::new(false))
}

fn listen(config: &ServerConfig) -> io::Result<TcpListener> {
    let listener = TcpListener::bind((config.bind_addr.as_str(), config.port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The state that the workers of one server share.
struct Shared {
    limits: ServerLimits,
    compat: CompatMode,
    allow_inline_lua: bool,
    metrics: ServerMetrics,
    jobs: ActiveJobs,
    /// Set when the server stops: an idle persistent connection closes.
    stopping: AtomicBool,
    /// The connections that have a connection worker.
    active: AtomicUsize,
    /// The connections that keep their worker for a next request.
    keep_alive: AtomicUsize,
}

impl Shared {
    fn new(limits: ServerLimits, config: &ServerConfig) -> Self {
        Self {
            limits,
            compat: config.compat,
            allow_inline_lua: config.compat.is_native() && config.allow_inline_lua_filters,
            metrics: ServerMetrics::default(),
            jobs: ActiveJobs::default(),
            stopping: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            keep_alive: AtomicUsize::new(0),
        }
    }

    /// Counts one connection that has a worker, until the guard drops.
    fn enter(&self) -> Slot<'_> {
        self.active.fetch_add(1, Ordering::AcqRel);
        Slot(&self.active)
    }

    /// Gives a persistent connection one of the [`MAX_KEEP_ALIVE`] places,
    /// while fewer than [`MAX_ACTIVE_FOR_KEEP_ALIVE`] connections have a
    /// worker. `None` means that the response closes the connection, so
    /// that idle connections cannot hold all workers.
    fn reserve_keep_alive(&self) -> Option<Slot<'_>> {
        if self.active.load(Ordering::Acquire) >= MAX_ACTIVE_FOR_KEEP_ALIVE {
            return None;
        }
        self.keep_alive
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_KEEP_ALIVE).then_some(count + 1)
            })
            .ok()
            .map(|_| Slot(&self.keep_alive))
    }
}

/// One count of a counter of [`Shared`]; the drop gives it back.
struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Service {
    shared: Arc<Shared>,
    connections: Workers<Connection>,
    _conversions: Workers<ConversionJob>,
    _preparation: Option<Preparation>,
}

impl Service {
    fn new(limits: ServerLimits, timeout: Duration, config: &ServerConfig) -> io::Result<Self> {
        let limits = v1::lua_limits(limits, config)?;
        let preparation = Preparation::start(timeout)?;
        let shared = Arc::new(Shared::new(limits, config));
        let config = config.clone();
        let conversions = Workers::start(
            "weavon-conversion",
            CONVERSION_WORKERS,
            8 << 20,
            move |job| {
                run_conversion(job, |request, deadline, cancel| {
                    let scope = Scope {
                        limits,
                        deadline,
                        cancel: cancel.clone(),
                        config: &config,
                    };
                    routes::route(request, &scope)
                })
            },
        )?;
        let jobs = conversions.sender()?.clone();
        let state = Arc::clone(&shared);
        let connections = Workers::start(
            "weavon-connection",
            CONNECTION_WORKERS,
            256 << 10,
            move |connection| {
                serve_connection(connection, &state, &jobs);
            },
        )?;
        Ok(Self {
            shared,
            connections,
            _conversions: conversions,
            _preparation: preparation,
        })
    }

    /// Accepts connections until `stop` is set or the listener fails. Then
    /// cancels each running job, so that the workers stop soon.
    fn accept(self, listener: TcpListener, timeout: Duration, stop: &AtomicBool) -> io::Result<()> {
        let result = self.accept_until(&listener, timeout, stop);
        self.shared.stopping.store(true, Ordering::Release);
        self.shared.jobs.cancel_all();
        result
    }

    fn accept_until(
        &self,
        listener: &TcpListener,
        timeout: Duration,
        stop: &AtomicBool,
    ) -> io::Result<()> {
        let connections = self.connections.sender()?;
        while !stop.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let connection = Connection {
                        stream,
                        deadline: Deadline::new(timeout),
                        accepted: Instant::now(),
                    };
                    match connections.try_send(connection) {
                        Ok(()) => {}
                        Err(TrySendError::Full(connection)) => {
                            self.shared.metrics.reject();
                            self.shared.metrics.respond(503);
                            reject_busy(&connection.stream);
                        }
                        Err(TrySendError::Disconnected(_)) => {
                            return Err(io::Error::other("Connection workers stopped."));
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::park_timeout(ACCEPT_INTERVAL)
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

struct Preparation(Option<JoinHandle<()>>);

impl Preparation {
    fn start(timeout: Duration) -> io::Result<Option<Self>> {
        if timeout.is_zero() {
            return Ok(None);
        }
        let (done, result) = channel::bounded(1);
        let task = thread::Builder::new()
            .name("weavon-prepare".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let _ = done.send(crate::convert::prepare());
            })?;
        let preparation = Self(Some(task));
        // Initialization can continue while the server handles requests
        // that do not use the highlighting registry.
        let wait = timeout.saturating_mul(2).min(MAX_PREPARATION_WAIT);
        match result.recv_timeout(wait) {
            Ok(result) => result.map_err(io::Error::other)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other(
                    "The preparation thread stopped unexpectedly.",
                ));
            }
        }
        Ok(Some(preparation))
    }
}

impl Drop for Preparation {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            let _ = task.join();
        }
    }
}

struct Connection {
    stream: TcpStream,
    deadline: Deadline,
    accepted: Instant,
}

struct ConversionJob {
    request: Request,
    deadline: Deadline,
    /// The token that the conversion checks. The connection worker cancels
    /// it when the request passes its deadline, and a server stop cancels it.
    cancel: CancelToken,
    response: SyncSender<Response>,
}

fn run_conversion(
    job: ConversionJob,
    run: impl FnOnce(Request, Deadline, &CancelToken) -> Response,
) {
    let cancelled = || job.deadline.remaining().is_zero() || job.cancel.is_cancelled();
    let response = if cancelled() {
        Response::empty(503)
    } else {
        let response = catch_unwind(AssertUnwindSafe(|| {
            run(job.request, job.deadline, &job.cancel)
        }))
        .unwrap_or_else(|_| Response::empty(500));
        if job.cancel.is_cancelled() {
            Response::empty(503)
        } else {
            response
        }
    };
    let _ = job.response.send(response);
}

/// Returns the response for a failed request read. A `/v1/` request in
/// native mode gets a JSON error body.
fn read_error(status: u16, structured: bool) -> Response {
    if structured {
        v1::read_error(status)
    } else {
        Response::empty(status)
    }
}

/// Serves the requests of one connection. An `HTTP/1.1` client can send up
/// to [`MAX_REQUESTS_PER_CONNECTION`] requests on it, each with a new
/// deadline, with a wait of up to [`KEEP_ALIVE_IDLE`] between them. A
/// response keeps the connection open only with a keep-alive place
/// ([`Shared::reserve_keep_alive`]) and inside the lifetime of the
/// connection: the request timeout, at least [`MIN_CONNECTION_LIFETIME`].
fn serve_connection(connection: Connection, shared: &Shared, jobs: &SyncSender<ConversionJob>) {
    let Connection {
        stream,
        deadline,
        accepted,
    } = connection;
    let _active = shared.enter();
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    let mut reader = RequestReader::new(&stream, deadline);
    let base_timeout = deadline.timeout();
    let lifetime = base_timeout.max(MIN_CONNECTION_LIFETIME);
    let conn_deadline = accepted + lifetime;
    for served in 1..=MAX_REQUESTS_PER_CONNECTION {
        let now = Instant::now();
        let life_left = conn_deadline.saturating_duration_since(now);
        if served > 1 && life_left.is_zero() {
            let _ = stream.shutdown(Shutdown::Write);
            return;
        }
        let req_deadline = if served == 1 {
            deadline
        } else {
            let Some(req) = Deadline::until_from(now, (now + base_timeout).min(conn_deadline))
            else {
                let _ = stream.shutdown(Shutdown::Write);
                return;
            };
            req
        };
        reader.set_deadline(req_deadline);
        let permitted = served < MAX_REQUESTS_PER_CONNECTION && !life_left.is_zero();
        // A connection whose lifetime already expired before its very first
        // request starts (`served == 1`) is forced to `Connection: close` and
        // gets `WRITE_GRACE` to emit that single closing response. Every other
        // request and response is strictly capped by `conn_deadline`.
        let effective_conn_deadline = if served == 1 && life_left.is_zero() {
            now + WRITE_GRACE
        } else {
            conn_deadline
        };
        let mut place = None;
        if !serve_request(
            &stream,
            &mut reader,
            RequestBudgets {
                request: req_deadline,
                conn_deadline: effective_conn_deadline,
            },
            permitted,
            &mut place,
            shared,
            jobs,
        ) {
            return;
        }
        let idle = KEEP_ALIVE_IDLE
            .min(base_timeout)
            .min(conn_deadline.saturating_duration_since(Instant::now()));
        if idle.is_zero() || !reader.wait_for_request(idle, &shared.stopping) {
            let _ = stream.shutdown(Shutdown::Write);
            return;
        }
        drop(place);
    }
}

/// The per-request deadline and the hard connection lifetime cap.
#[derive(Clone, Copy)]
struct RequestBudgets {
    request: Deadline,
    conn_deadline: Instant,
}

/// Serves one request. Returns `true` when the response keeps the
/// connection open for a next request. With `permitted`, a keep-alive
/// request gets a keep-alive place in `place` when one is free; else the
/// response has `Connection: close`.
fn serve_request<'a>(
    stream: &TcpStream,
    reader: &mut RequestReader<'_>,
    budgets: RequestBudgets,
    permitted: bool,
    place: &mut Option<Slot<'a>>,
    shared: &'a Shared,
    jobs: &SyncSender<ConversionJob>,
) -> bool {
    let deadline = budgets.request;
    let conn_deadline = budgets.conn_deadline;
    let _in_flight = shared.metrics.enter();
    let respond = |status: u16| {
        if status == 503 {
            shared.metrics.timeout();
        }
        shared.metrics.respond(status);
    };
    if deadline.remaining().is_zero() {
        respond(503);
        send_timeout(stream, conn_deadline, true);
        return false;
    }
    let native = shared.compat.is_native();
    let mut request = match reader.head(shared.allow_inline_lua) {
        Ok(request) => request,
        Err(error) => {
            if let Some(status) = error.status() {
                respond(status);
                let response = if error == ReadError::LuaHeaderLimit {
                    v1::lua_header_too_large()
                } else {
                    Response::empty(status)
                };
                send(stream, response, false, deadline, conn_deadline, true);
            }
            return false;
        }
    };
    let is_head = request.method == "HEAD";
    let structured = native && v1::handles(&request.target);
    request.body = match reader.body(&request, shared.limits.max_body_bytes) {
        Ok(body) => body,
        Err(error) => {
            if let Some(status) = error.status() {
                let mut response = read_error(status, structured);
                if status == 400 && request.header("origin").is_some() {
                    response.allow_origin();
                }
                respond(status);
                send(stream, response, is_head, deadline, conn_deadline, true);
            }
            return false;
        }
    };
    let keep_alive =
        request.keep_alive && permitted && !shared.stopping.load(Ordering::Acquire) && {
            *place = shared.reserve_keep_alive();
            place.is_some()
        };
    if native && let Some(response) = metrics::route(&request, &shared.metrics) {
        respond(response.status);
        return send_reply(
            stream,
            response,
            is_head,
            deadline,
            conn_deadline,
            keep_alive,
        );
    }
    let cancel = CancelToken::new();
    let _registration = shared.jobs.register(&cancel);
    let (response, result) = channel::bounded(1);
    let job = ConversionJob {
        request,
        deadline,
        cancel: cancel.clone(),
        response,
    };
    let response = match jobs.try_send(job) {
        Ok(()) => match result.recv_timeout(deadline.remaining()) {
            Ok(response) => {
                shared.metrics.convert();
                // A job that stops in the queue or by a cancel gives an empty
                // 503, and a panic gives an empty 500. A `/v1/` request
                // always gets a JSON error body.
                if structured && response.status >= 400 && response.body.is_empty() {
                    read_error(response.status, structured)
                } else {
                    response
                }
            }
            Err(_) => {
                // Stop the conversion at its next check, so that the worker
                // does not run past the deadline.
                cancel.cancel();
                read_error(503, structured)
            }
        },
        Err(_) => {
            shared.metrics.reject();
            shared.metrics.respond(503);
            send(
                stream,
                read_error(503, structured),
                is_head,
                deadline,
                conn_deadline,
                false,
            );
            return false;
        }
    };
    respond(response.status);
    send_reply(
        stream,
        response,
        is_head,
        deadline,
        conn_deadline,
        keep_alive,
    )
}

/// Writes the response to a request whose body the server read in full.
/// With `keep_alive`, a response that is not 503 keeps the connection open;
/// returns `true` when the write succeeds and the connection stays open.
fn send_reply(
    stream: &TcpStream,
    response: Response,
    head: bool,
    deadline: Deadline,
    conn_deadline: Instant,
    keep_alive: bool,
) -> bool {
    if !keep_alive || response.status == 503 {
        send(stream, response, head, deadline, conn_deadline, false);
        return false;
    }
    let Some(write_limit) = write_deadline(deadline, conn_deadline) else {
        let _ = stream.shutdown(Shutdown::Write);
        return false;
    };
    write_response(stream, response, head, write_limit, true).is_ok()
}

/// Writes a response. A 503 response gets only a short write time.
fn send(
    stream: &TcpStream,
    response: Response,
    head: bool,
    deadline: Deadline,
    conn_deadline: Instant,
    drain: bool,
) {
    let limit = if response.status == 503 {
        let now = Instant::now();
        let end = (now + WRITE_GRACE).min(conn_deadline);
        let Some(limit) = Deadline::until_from(now, end) else {
            let _ = stream.shutdown(Shutdown::Write);
            return;
        };
        limit
    } else {
        let Some(limit) = write_deadline(deadline, conn_deadline) else {
            let _ = stream.shutdown(Shutdown::Write);
            return;
        };
        limit
    };
    finish_response(stream, response, head, limit, drain);
}

/// Returns the time to write a response: the rest of the request time (with a
/// minimum allowance between `WRITE_GRACE` and `MIN_WRITE_TIME`), strictly
/// clamped to `conn_deadline` using a single clock sample so the write deadline
/// can never drift past `conn_deadline`. Returns `None` once `conn_deadline`
/// has passed.
fn write_deadline(deadline: Deadline, conn_deadline: Instant) -> Option<Deadline> {
    let now = Instant::now();
    let floor = deadline.timeout().clamp(WRITE_GRACE, MIN_WRITE_TIME);
    let wanted = deadline
        .instant()
        .map_or(now + floor, |end| end.max(now + floor));
    Deadline::until_from(now, wanted.min(conn_deadline))
}

/// Rejects a connection when all connection workers are busy. The socket
/// stays non-blocking and gets one write attempt, so a slow peer cannot
/// stall the accept loop.
fn reject_busy(mut stream: &TcpStream) {
    if stream.set_nonblocking(true).is_ok() {
        let _ = stream.write(Response::empty(503).head().as_bytes());
    }
    let _ = stream.shutdown(Shutdown::Write);
}

fn send_timeout(stream: &TcpStream, conn_deadline: Instant, drain: bool) {
    let now = Instant::now();
    let end = (now + WRITE_GRACE).min(conn_deadline);
    let Some(limit) = Deadline::until_from(now, end) else {
        let _ = stream.shutdown(Shutdown::Write);
        return;
    };
    finish_response(stream, Response::empty(503), false, limit, drain);
}

fn finish_response(
    stream: &TcpStream,
    response: Response,
    head: bool,
    deadline: Deadline,
    drain: bool,
) {
    let _ = write_response(stream, response, head, deadline, false);
    let _ = stream.shutdown(Shutdown::Write);
    if drain {
        drain_unread_body(stream);
    }
}

fn drain_unread_body(mut stream: &TcpStream) {
    let deadline = Deadline::new(WRITE_GRACE);
    let mut buffer = [0_u8; 8192];
    let mut bytes_left = 32 << 20;
    while bytes_left != 0 {
        let remaining = deadline.remaining();
        if remaining.is_zero() || stream.set_read_timeout(Some(remaining)).is_err() {
            break;
        }
        let chunk = bytes_left.min(buffer.len());
        match stream.read(&mut buffer[..chunk]) {
            Ok(0) | Err(_) => break,
            Ok(bytes) => bytes_left -= bytes,
        }
    }
}

struct Workers<T> {
    jobs: Option<SyncSender<T>>,
    threads: Vec<JoinHandle<()>>,
}

impl<T: Send + 'static> Workers<T> {
    fn start(
        name: &str,
        count: usize,
        stack_size: usize,
        run: impl Fn(T) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let (sender, receiver) = channel::bounded(count);
        let receiver = Arc::new(Mutex::new(receiver));
        let run = Arc::new(run);
        let mut pool = Self {
            jobs: Some(sender),
            threads: Vec::with_capacity(count),
        };
        for index in 0..count {
            let receiver = Arc::clone(&receiver);
            let run = Arc::clone(&run);
            let task = thread::Builder::new()
                .name(format!("{name}-{index}"))
                .stack_size(stack_size)
                .spawn(move || {
                    while let Some(job) = receive(&receiver) {
                        let _ = catch_unwind(AssertUnwindSafe(|| run(job)));
                    }
                })?;
            pool.threads.push(task);
        }
        Ok(pool)
    }

    fn sender(&self) -> io::Result<&SyncSender<T>> {
        self.jobs
            .as_ref()
            .ok_or_else(|| io::Error::other("The worker pool is closed."))
    }
}

fn receive<T>(receiver: &Mutex<Receiver<T>>) -> Option<T> {
    receiver.lock().ok()?.recv()
}

impl<T> Drop for Workers<T> {
    fn drop(&mut self) {
        drop(self.jobs.take());
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    fn submit(
        pool: &Workers<ConversionJob>,
        target: &str,
        deadline: Deadline,
    ) -> Receiver<Response> {
        let (response, result) = channel::bounded(1);
        let request = Request::test_get(target);
        assert!(
            pool.sender()
                .unwrap()
                .send(ConversionJob {
                    request,
                    deadline,
                    cancel: CancelToken::new(),
                    response,
                })
                .is_ok()
        );
        result
    }

    #[test]
    fn conversion_panic_returns_500_and_the_worker_accepts_the_next_job() {
        let pool = Workers::start("test-conversion", 1, 256 << 10, |job| {
            run_conversion(job, |request, _, _| {
                assert_ne!(request.target, "/panic");
                Response::empty(200)
            });
        })
        .unwrap();
        let wait = Duration::from_secs(2);
        let first = submit(&pool, "/panic", Deadline::new(wait));
        assert_eq!(first.recv_timeout(wait).unwrap().status, 500);
        let next = submit(&pool, "/version", Deadline::new(wait));
        assert_eq!(next.recv_timeout(wait).unwrap().status, 200);
    }

    #[test]
    fn connection_worker_continues_after_a_panic() {
        let (finished, outcome) = channel::bounded(1);
        let pool = Workers::start("test-connection", 1, 256 << 10, move |job| {
            assert_ne!(job, 0);
            finished.send(job).unwrap();
        })
        .unwrap();
        pool.sender().unwrap().send(0).unwrap();
        pool.sender().unwrap().send(1).unwrap();
        assert_eq!(outcome.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
    }

    #[test]
    fn a_conversion_that_checks_its_deadline_frees_the_worker() {
        let (entered, started) = channel::bounded(1);
        let pool = Workers::start("test-conversion", 1, 256 << 10, move |job| {
            run_conversion(job, |request, deadline, _| {
                if request.target == "/slow" {
                    let mut context = weavon_core::Context::pure();
                    context.set_deadline(deadline.instant());
                    entered.send(()).unwrap();
                    while context.check_deadline().is_ok() {
                        thread::park_timeout(Duration::from_millis(1));
                    }
                    return Response::empty(503);
                }
                Response::empty(200)
            });
        })
        .unwrap();
        let wait = Duration::from_secs(2);
        let first = submit(&pool, "/slow", Deadline::new(Duration::from_millis(100)));
        started.recv_timeout(wait).unwrap();
        let next = submit(&pool, "/version", Deadline::new(wait));
        assert_eq!(first.recv_timeout(wait).unwrap().status, 503);
        assert_eq!(next.recv_timeout(wait).unwrap().status, 200);
    }

    #[test]
    fn response_can_be_written_after_the_conversion_deadline() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        send(
            &stream,
            Response::with_body(200, "text/plain", "ready"),
            false,
            Deadline::new(Duration::ZERO),
            Instant::now() + Duration::from_secs(5),
            false,
        );
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 "));
        assert!(response.ends_with("ready"));
    }

    /// Review Neon 1.3.3: a short request timeout also bounds the time that
    /// a slow reader holds a connection worker, and the write time never
    /// exceeds the remaining connection lifetime.
    #[test]
    fn the_write_time_follows_the_request_timeout() {
        let far = Instant::now() + Duration::from_secs(120);
        let second = Duration::from_secs(1);
        assert!(
            write_deadline(Deadline::new(second), far)
                .unwrap()
                .remaining()
                <= second
        );
        assert!(
            write_deadline(Deadline::new(Duration::ZERO), far)
                .unwrap()
                .remaining()
                > Duration::ZERO
        );
        let long = Duration::from_secs(60);
        assert!(
            write_deadline(Deadline::new(long), far)
                .unwrap()
                .remaining()
                > MIN_WRITE_TIME
        );
        let short_cap = Duration::from_millis(50);
        let clamped = write_deadline(Deadline::new(long), Instant::now() + short_cap).unwrap();
        assert!(clamped.remaining() <= short_cap);
        assert!(write_deadline(Deadline::new(long), Instant::now()).is_none());
    }

    /// A request that passes its deadline cancels the token of its job, so
    /// that the conversion worker stops at its next check.
    #[test]
    fn a_request_timeout_cancels_the_job_token() {
        let (observed, cancelled) = channel::bounded(1);
        let pool = Workers::start("test-conversion", 1, 256 << 10, move |job| {
            run_conversion(job, |_, _, cancel| {
                let wait = std::time::Instant::now();
                while !cancel.is_cancelled() && wait.elapsed() < Duration::from_secs(5) {
                    thread::park_timeout(Duration::from_millis(1));
                }
                observed.send(cancel.is_cancelled()).unwrap();
                Response::empty(200)
            });
        })
        .unwrap();
        let shared = Shared::new(ServerLimits::default(), &ServerConfig::default());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .write_all(b"GET /version HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let (stream, _) = listener.accept().unwrap();
        let started = std::time::Instant::now();
        let connection = Connection {
            stream,
            deadline: Deadline::new(Duration::from_millis(200)),
            accepted: Instant::now(),
        };
        serve_connection(connection, &shared, pool.sender().unwrap());
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 503 "), "{response}");
        assert!(cancelled.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(shared.metrics.timeouts(), 1);
    }

    #[test]
    fn keep_alive_places_are_limited_and_come_back() {
        let shared = Shared::new(ServerLimits::default(), &ServerConfig::default());
        let places: Vec<_> = (0..MAX_KEEP_ALIVE)
            .map(|_| shared.reserve_keep_alive())
            .collect();
        assert!(places.iter().all(Option::is_some));
        assert!(shared.reserve_keep_alive().is_none());
        drop(places);
        assert_eq!(shared.keep_alive.load(Ordering::Acquire), 0);
        // Many connections with a worker: each response closes.
        let active: Vec<_> = (0..MAX_ACTIVE_FOR_KEEP_ALIVE)
            .map(|_| shared.enter())
            .collect();
        assert!(shared.reserve_keep_alive().is_none());
        drop(active);
        assert_eq!(shared.active.load(Ordering::Acquire), 0);
        assert!(shared.reserve_keep_alive().is_some());
    }

    #[test]
    fn a_connection_past_its_lifetime_closes_after_the_response() {
        let pool = Workers::start("test-conversion", 1, 1 << 20, |job: ConversionJob| {
            run_conversion(job, |_, _, _| Response::empty(200));
        })
        .unwrap();
        let shared = Shared::new(ServerLimits::default(), &ServerConfig::default());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .write_all(b"GET /version HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let (stream, _) = listener.accept().unwrap();
        let connection = Connection {
            stream,
            deadline: Deadline::new(Duration::from_secs(5)),
            // The connection was accepted before its lifetime.
            accepted: Instant::now() - MIN_CONNECTION_LIFETIME,
        };
        serve_connection(connection, &shared, pool.sender().unwrap());
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
        assert!(response.contains("Connection: close"), "{response}");
        assert_eq!(shared.active.load(Ordering::Acquire), 0);
        assert_eq!(shared.keep_alive.load(Ordering::Acquire), 0);
    }

    /// Review Neon 1.3.2: a connection past the queue gets the 503 reply from
    /// a non-blocking write.
    #[test]
    fn a_busy_server_rejects_a_connection_with_503() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::yield_now(),
                Err(error) => panic!("{error}"),
            }
        };
        reject_busy(&stream);
        drop(stream);
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert_eq!(
            response,
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
    }
}

//! The conversions of `weavon server` and `pandoc-server.cgi` in child
//! processes of the `weavon` program.
//!
//! The parent reads the HTTP request and sends it to a child as one job.
//! The child routes it as the server process does in [`Isolation::InProcess`]
//! mode and sends the response back. The parent does not decode the
//! document.
//!
//! [`Isolation::InProcess`]: crate::worker::Isolation::InProcess

use std::borrow::Cow;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use weavon::memory::{LimitOptions, MemoryLimit};
use weavon_core::{CancelToken, CompatMode};

use crate::http::{Deadline, Request, Response};
use crate::routes::{self, Scope};
use crate::worker::{Child, Decoder, Encoder, Job, Outcome};
use crate::{ServerConfig, ServerLimits, v1};

/// The worker kind of an HTTP child.
const KIND: &str = "http";

/// A child whose peak live heap passed this value during a request is
/// replaced, because the allocator keeps freed memory.
const REPLACE_AFTER_PEAK: u64 = 32 << 20;

/// The time that a child gets after the deadline of its request to send
/// its own timeout response, before the parent stops it.
const KILL_GRACE: Duration = Duration::from_millis(250);

/// The routes of an HTTP child, with the settings of its server.
pub(crate) struct HttpJob {
    config: ServerConfig,
    limits: ServerLimits,
}

impl HttpJob {
    /// Reads the settings frame of an HTTP child.
    pub(crate) fn new(settings: &[u8]) -> io::Result<Self> {
        let mut settings = Decoder(settings);
        let compat = if settings.flag()? {
            CompatMode::Native
        } else {
            CompatMode::Pandoc3_14
        };
        let allow_inline_lua_filters = settings.flag()?;
        let mut lua_filters = std::collections::BTreeMap::new();
        for _ in 0..settings.u64()? {
            let name = settings.str()?.to_owned();
            lua_filters.insert(name, settings.str()?.to_owned());
        }
        let max_lua_instructions = settings.u64()?;
        let mut size =
            || -> io::Result<usize> { usize::try_from(settings.u64()?).map_err(io::Error::other) };
        let limits = ServerLimits {
            max_lua_instructions,
            max_body_bytes: size()?,
            max_response_bytes: size()?,
            max_lua_memory_bytes: size()?,
            max_lua_filter_bytes: size()?,
        };
        // The first request of the child does not pay for the start of the
        // highlighting registry.
        crate::convert::prepare().map_err(io::Error::other)?;
        Ok(Self {
            config: ServerConfig {
                compat,
                lua_filters,
                allow_inline_lua_filters,
                ..ServerConfig::default()
            },
            limits,
        })
    }

    /// Returns the settings frame of a child of a server with `config` and
    /// `limits`.
    fn settings(config: &ServerConfig, limits: ServerLimits) -> Vec<u8> {
        let mut settings = Encoder::default();
        settings.flag(config.compat.is_native());
        settings.flag(config.allow_inline_lua_filters);
        settings.u64(config.lua_filters.len() as u64);
        for (name, source) in &config.lua_filters {
            settings.str(name);
            settings.str(source);
        }
        settings.u64(limits.max_lua_instructions);
        for size in [
            limits.max_body_bytes,
            limits.max_response_bytes,
            limits.max_lua_memory_bytes,
            limits.max_lua_filter_bytes,
        ] {
            settings.u64(size as u64);
        }
        settings.0
    }
}

impl Job for HttpJob {
    fn run(&mut self, payload: &[u8]) -> Vec<u8> {
        let response = match decode_job(payload) {
            Ok((request, path, query, time_left)) => {
                let scope = Scope {
                    limits: self.limits,
                    deadline: Deadline::new(time_left),
                    cancel: CancelToken::new(),
                    config: &self.config,
                };
                catch_unwind(AssertUnwindSafe(|| {
                    routes::route_path(&request, &path, &query, &scope)
                }))
                .unwrap_or_else(|_| Response::empty(500))
            }
            Err(_) => Response::empty(500),
        };
        encode_response(&response)
    }
}

fn encode_job(request: &Request, path: &str, query: &str, time_left: Duration) -> Vec<u8> {
    let mut job = Encoder::default();
    job.u64(u64::try_from(time_left.as_millis()).unwrap_or(u64::MAX));
    job.str(&request.method);
    job.str(&request.target);
    job.str(path);
    job.str(query);
    job.u64(request.headers.len() as u64);
    for (name, value) in &request.headers {
        job.str(name);
        job.str(value);
    }
    job.bytes(&request.body);
    job.flag(request.keep_alive);
    job.flag(request.http_1_1);
    job.0
}

fn decode_job(payload: &[u8]) -> io::Result<(Request, String, String, Duration)> {
    let mut job = Decoder(payload);
    let time_left = Duration::from_millis(job.u64()?);
    let method = job.str()?.to_owned();
    let target = job.str()?.to_owned();
    let path = job.str()?.to_owned();
    let query = job.str()?.to_owned();
    let mut headers = Vec::new();
    for _ in 0..job.u64()? {
        let name = job.str()?.to_owned();
        headers.push((name, job.str()?.to_owned()));
    }
    let request = Request {
        method,
        target,
        headers,
        body: job.bytes()?.to_vec(),
        keep_alive: job.flag()?,
        http_1_1: job.flag()?,
    };
    Ok((request, path, query, time_left))
}

fn encode_response(response: &Response) -> Vec<u8> {
    let mut reply = Encoder::default();
    reply.u64(u64::from(response.status));
    reply.u64(response.headers.len() as u64);
    for (name, value) in &response.headers {
        reply.str(name);
        reply.str(value);
    }
    reply.bytes(&response.body);
    reply.0
}

fn decode_response(payload: &[u8]) -> io::Result<Response> {
    let mut reply = Decoder(payload);
    let status = u16::try_from(reply.u64()?).map_err(io::Error::other)?;
    let mut headers = Vec::new();
    for _ in 0..reply.u64()? {
        let name = Cow::Owned(reply.str()?.to_owned());
        headers.push((name, Cow::Owned(reply.str()?.to_owned())));
    }
    Ok(Response {
        status,
        headers,
        body: reply.bytes()?.to_vec(),
    })
}

/// The children of one server, each with the memory limit of the server.
/// A conversion thread takes an idle child for each request.
pub(crate) struct Pool {
    program: PathBuf,
    limit: MemoryLimit,
    /// `true` for a native server, which has `/v1/` and `--max-memory`.
    native: bool,
    settings: Vec<u8>,
    idle: Mutex<Vec<Child>>,
}

impl Pool {
    /// Starts `count` children of `program`.
    pub(crate) fn start(
        program: &Path,
        limit: MemoryLimit,
        config: &ServerConfig,
        limits: ServerLimits,
        count: usize,
    ) -> io::Result<Self> {
        let settings = HttpJob::settings(config, limits);
        let idle = (0..count)
            .map(|_| Child::start(program, limit, KIND, &settings))
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            program: program.to_owned(),
            limit,
            native: config.compat.is_native(),
            settings,
            idle: Mutex::new(idle),
        })
    }

    fn start_child(&self) -> io::Result<Child> {
        Child::start(&self.program, self.limit, KIND, &self.settings)
    }

    /// Runs `request` in a child and gives the response to `respond`. A
    /// child that stopped, or whose peak live heap passed
    /// [`REPLACE_AFTER_PEAK`], is replaced after the response.
    pub(crate) fn run(
        &self,
        request: &Request,
        deadline: Deadline,
        cancel: &CancelToken,
        respond: impl FnOnce(Response),
    ) {
        let structured = self.native && v1::handles(&request.target);
        let taken = self.idle.lock().ok().and_then(|mut idle| idle.pop());
        let Some(mut child) = taken.map_or_else(|| self.start_child().ok(), Some) else {
            respond(error_response(500, structured));
            return;
        };
        let (path, query) = request
            .target
            .split_once('?')
            .unwrap_or((&request.target, ""));
        let job = encode_job(request, path, query, deadline.remaining());
        let kill_at = deadline
            .instant()
            .and_then(|instant| instant.checked_add(KILL_GRACE));
        let outcome = child.run(&job, kill_at, &|| cancel.is_cancelled());
        let keeps_child = outcome.keeps_child(REPLACE_AFTER_PEAK);
        respond(self.response(outcome, structured));
        let next = if keeps_child {
            Some(child)
        } else {
            drop(child);
            self.start_child().ok()
        };
        if let (Some(next), Ok(mut idle)) = (next, self.idle.lock()) {
            idle.push(next);
        }
    }

    /// Returns the response for the outcome of a request.
    fn response(&self, outcome: Outcome, structured: bool) -> Response {
        match outcome {
            Outcome::Reply { payload, .. } => {
                decode_response(&payload).unwrap_or_else(|_| error_response(500, structured))
            }
            Outcome::MemoryStop => {
                let options = if self.native {
                    LimitOptions::Memory
                } else {
                    LimitOptions::None
                };
                memory_response(self.limit.message(options), structured)
            }
            Outcome::Stopped => error_response(504, structured),
            Outcome::Failed(_) => error_response(500, structured),
        }
    }
}

/// Returns an error response with no details. A `/v1/` request gets a
/// JSON body.
fn error_response(status: u16, structured: bool) -> Response {
    if structured {
        v1::read_error(status)
    } else {
        Response::empty(status)
    }
}

/// Returns the `413` response of a conversion that the memory limit
/// stopped.
fn memory_response(message: String, structured: bool) -> Response {
    if structured {
        v1::memory_stop(message)
    } else {
        Response::with_body(413, "text/plain; charset=utf-8", message)
    }
}

/// Runs one CGI request in a new child of `program` and returns the
/// response. The CGI service is always in compat mode.
pub(crate) fn run_cgi_request(
    program: &Path,
    request: &Request,
    path: &str,
    query: &str,
    deadline: Deadline,
) -> Response {
    let limits = ServerLimits::default();
    let limit = MemoryLimit::for_input(limits.max_body_bytes as u64);
    let settings = HttpJob::settings(&ServerConfig::default(), limits);
    let job = encode_job(request, path, query, deadline.remaining());
    let kill_at = deadline
        .instant()
        .and_then(|instant| instant.checked_add(KILL_GRACE));
    match crate::worker::run_once(program, limit, KIND, &settings, &job, kill_at) {
        Outcome::Reply { payload, .. } => {
            decode_response(&payload).unwrap_or_else(|_| Response::empty(500))
        }
        Outcome::MemoryStop => memory_response(limit.message(LimitOptions::None), false),
        Outcome::Stopped => Response::empty(503),
        Outcome::Failed(_) => Response::empty(500),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_and_a_response_come_back_from_their_frames() {
        let request = Request {
            method: "POST".into(),
            target: "/v1/convert?to=html".into(),
            headers: vec![("content-type".into(), "text/markdown".into())],
            body: b"# Title".to_vec(),
            keep_alive: true,
            http_1_1: true,
        };
        let job = encode_job(&request, "/v1/convert", "to=html", Duration::from_secs(3));
        let (back, path, query, time_left) = decode_job(&job).unwrap();
        assert_eq!(
            (back.method.as_str(), back.target.as_str()),
            ("POST", "/v1/convert?to=html")
        );
        assert_eq!((path.as_str(), query.as_str()), ("/v1/convert", "to=html"));
        assert_eq!(back.headers, request.headers);
        assert_eq!(back.body, request.body);
        assert!(back.keep_alive && back.http_1_1);
        assert_eq!(time_left, Duration::from_secs(3));

        let mut response = Response::with_body(200, "text/html", "<h1>Title</h1>");
        response.allow_origin();
        let back = decode_response(&encode_response(&response)).unwrap();
        assert_eq!(back.status, 200);
        assert_eq!(back.headers, response.headers);
        assert_eq!(back.body, response.body);
    }

    #[test]
    fn the_settings_of_a_native_server_come_back_in_the_child() {
        let mut config = ServerConfig::default().with_compat(CompatMode::Native);
        config.allow_inline_lua_filters = true;
        config
            .lua_filters
            .insert("upper".into(), "return {}".into());
        let limits = ServerLimits {
            max_body_bytes: 7,
            ..ServerLimits::default()
        };
        let job = HttpJob::new(&HttpJob::settings(&config, limits)).unwrap();
        assert_eq!(job.config.compat, CompatMode::Native);
        assert!(job.config.allow_inline_lua_filters);
        assert_eq!(job.config.lua_filters, config.lua_filters);
        assert_eq!(job.limits, limits);
    }
}

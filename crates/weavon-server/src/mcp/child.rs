//! Tool calls in child processes of the `weavon` program.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use weavon::DEADLINE_MESSAGE;
use weavon::ast::json::JsonValue;
use weavon::memory::LimitOptions;

use super::{Fail, McpConfig, McpServer, tool_result};
use crate::rpc::{self, INTERNAL_ERROR, INVALID_PARAMS};
use crate::worker::{self, Decoder, Encoder, Isolation, Outcome};

/// The largest number of child processes of one server at one time.
pub const MAX_CHILDREN: usize = 4;

/// The time that a child gets after the deadline of its call to send its
/// own deadline error, before the parent stops it.
const KILL_GRACE: Duration = Duration::from_secs(1);

/// One place of [`MAX_CHILDREN`]. The place is free again when the value
/// is dropped.
struct ChildPlace<'a>(&'a AtomicUsize);

impl<'a> ChildPlace<'a> {
    fn take(active: &'a AtomicUsize) -> Option<Self> {
        let before = active.fetch_add(1, Ordering::AcqRel);
        // A refused place is dropped here and gives its count back.
        let place = Self(active);
        (before < MAX_CHILDREN).then_some(place)
    }
}

impl Drop for ChildPlace<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl McpServer {
    /// Runs the tool call in a new child process of `program`.
    pub(super) fn call_in_child(
        &self,
        program: &Path,
        params: Option<JsonValue<'_>>,
        deadline: Option<Instant>,
    ) -> Result<String, Fail> {
        let limit = self.config.memory_limit();
        let Some(_place) = ChildPlace::take(&self.children) else {
            return Ok(tool_result(Err(format!(
                "The server runs {MAX_CHILDREN} tool calls at one time. Send the call again when one ends."
            ))));
        };
        let params = params.map_or_else(|| "null".to_owned(), |params| params.to_compact_json());
        let time_left = deadline.map_or(self.config.timeout, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        let settings = ChildJob::settings(&self.config, self.root.as_deref());
        let job = ChildJob::job(time_left, &params);
        let kill_at = deadline.and_then(|deadline| deadline.checked_add(KILL_GRACE));
        match worker::run_once(program, limit, "mcp", &settings, &job, kill_at) {
            Outcome::Reply { payload, .. } => ChildJob::reply(&payload)
                .unwrap_or_else(|error| Err((INTERNAL_ERROR, error.to_string()))),
            Outcome::MemoryStop => Ok(tool_result(
                Err(limit.message(LimitOptions::MemoryAndInput)),
            )),
            Outcome::Stopped => Ok(tool_result(Err(DEADLINE_MESSAGE.to_owned()))),
            Outcome::Failed(message) => Err((INTERNAL_ERROR, message)),
        }
    }
}

/// The tool calls of `weavon mcp` in a child process. The settings frame
/// holds the [`McpConfig`] without its token. Each job holds the time left
/// of the call and its parameters as JSON.
pub(crate) struct ChildJob(McpServer);

impl ChildJob {
    pub(crate) fn new(settings: &[u8]) -> io::Result<Self> {
        let mut settings = Decoder(settings);
        let has_root = settings.flag()?;
        let root = settings.str()?;
        let config = McpConfig {
            root: has_root.then(|| root.into()),
            allow_write: settings.flag()?,
            allow_network: settings.flag()?,
            token: None,
            timeout: Duration::from_millis(settings.u64()?),
            max_input: settings.u64()?,
            max_memory: None,
            isolation: Isolation::InProcess,
        };
        McpServer::new(config).map(Self)
    }

    /// Returns the settings frame of a child of a server with `config` and
    /// the canonical root `root`.
    fn settings(config: &McpConfig, root: Option<&str>) -> Vec<u8> {
        let mut settings = Encoder::default();
        settings.flag(root.is_some());
        settings.str(root.unwrap_or_default());
        settings.flag(config.allow_write);
        settings.flag(config.allow_network);
        settings.u64(u64::try_from(config.timeout.as_millis()).unwrap_or(u64::MAX));
        settings.u64(config.max_input);
        settings.0
    }

    /// Returns the payload of a job.
    fn job(time_left: Duration, params: &str) -> Vec<u8> {
        let mut job = Encoder::default();
        job.u64(u64::try_from(time_left.as_millis()).unwrap_or(u64::MAX));
        job.str(params);
        job.0
    }

    /// Reads the reply of a job.
    fn reply(payload: &[u8]) -> io::Result<Result<String, Fail>> {
        let mut reply = Decoder(payload);
        Ok(if reply.flag()? {
            Ok(reply.str()?.to_owned())
        } else {
            let code = reply.u64()?.cast_signed();
            Err((code, reply.str()?.to_owned()))
        })
    }
}

impl crate::worker::Job for ChildJob {
    fn run(&mut self, payload: &[u8]) -> Vec<u8> {
        let result = (|| {
            let mut job = Decoder(payload);
            let deadline = Instant::now().checked_add(Duration::from_millis(job.u64().ok()?));
            let tape = rpc::parse(job.bytes().ok()?).ok()?;
            Some(self.0.call_tool(Some(tape.root()), deadline))
        })()
        .unwrap_or_else(|| Err((INVALID_PARAMS, "a bad job frame".to_owned())));
        let mut reply = Encoder::default();
        reply.flag(result.is_ok());
        match result {
            Ok(text) => reply.str(&text),
            Err((code, message)) => {
                reply.u64(code.cast_unsigned());
                reply.str(&message);
            }
        }
        reply.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_runs_at_most_max_children_at_one_time() {
        let active = AtomicUsize::new(0);
        let places: Vec<_> = (0..MAX_CHILDREN)
            .map(|_| ChildPlace::take(&active).unwrap())
            .collect();
        assert!(ChildPlace::take(&active).is_none());
        assert_eq!(active.load(Ordering::Acquire), MAX_CHILDREN);
        drop(places);
        assert_eq!(active.load(Ordering::Acquire), 0);
        assert!(ChildPlace::take(&active).is_some());
    }
}

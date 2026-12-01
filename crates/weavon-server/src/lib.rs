//! The HTTP and CGI conversion services for Weavon.

#![forbid(unsafe_code)]

mod cgi;
mod citations;
mod cli;
mod convert;
mod http;
mod metrics;
mod params;
mod routes;
mod server;
mod v1;

pub use cgi::run_cgi;
pub use cli::{ServerArgError, ServerCliAction, parse_server_args};
pub use server::{ServerHandle, bind_server, bind_server_with_limits, run_server};
pub use weavon_core::CompatMode;

/// Settings for the HTTP conversion service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// The TCP port on which to listen. Zero selects an available port.
    pub port: u16,
    /// The request timeout in seconds.
    pub timeout_secs: u64,
    /// The local address on which to listen.
    pub bind_addr: String,
    /// The server mode. [`CompatMode::Pandoc3_13`], the default, serves only
    /// the Pandoc 3.13 routes. [`CompatMode::Native`] also serves `/healthz`,
    /// `/metrics` and the `/v1/` routes.
    pub compat: CompatMode,
}

impl ServerConfig {
    /// Returns the settings with the server mode `mode`.
    #[must_use]
    pub fn with_compat(mut self, mode: CompatMode) -> Self {
        self.compat = mode;
        self
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            port: 3030,
            timeout_secs: 2,
            bind_addr: "0.0.0.0".into(),
            compat: CompatMode::Pandoc3_13,
        }
    }
}

/// Byte limits for the HTTP conversion service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerLimits {
    /// Maximum number of bytes in a request body after transfer decoding.
    pub max_body_bytes: usize,
    /// Maximum number of bytes in a response body.
    pub max_response_bytes: usize,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            max_body_bytes: 16 << 20,
            max_response_bytes: 32 << 20,
        }
    }
}

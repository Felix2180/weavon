//! `weavon mcp`: the Model Context Protocol server.

use weavon::{Error, Result};

pub(super) const USAGE: &str = "\
Usage: weavon mcp [OPTIONS]

Serves the Model Context Protocol on standard input and standard output,
or on Streamable HTTP at /mcp with --http. The tools are convert, extract,
chunk, diff, lint, inspect, fmt and resolve_citations.

Options:
      --http ADDR       Serve HTTP on a loopback address, for example
                        127.0.0.1:8808.
      --token SECRET    Require `Authorization: Bearer SECRET` on HTTP.
                        The default is the WEAVON_MCP_TOKEN variable.
      --root DIR        Permit file paths in DIR only (the current folder).
      --sandbox         Permit no file paths: inline input only.
      --allow-write     Permit writes in the root (the citation lockfile).
      --allow-network   Permit fetches from the citation services.
      --timeout SECS    The time limit of one tool call (30).
  -h, --help            Show this text.
";

#[cfg(not(feature = "server"))]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(Error::App("weavon mcp needs the `server` feature".into()))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use std::time::Duration;
    use weavon_server::mcp::{McpConfig, McpServer, bind_mcp_http, run_mcp_stdio};

    use super::args::{Arg, Args};

    const KNOWN: &[&str] = &[
        "http",
        "token",
        "root",
        "sandbox",
        "allow-write",
        "allow-network",
        "timeout",
        "help",
    ];
    let mut args = Args::new("mcp", KNOWN, arguments);
    let mut config = McpConfig {
        root: Some(".".into()),
        token: std::env::var("WEAVON_MCP_TOKEN")
            .ok()
            .filter(|t| !t.is_empty()),
        ..McpConfig::default()
    };
    let (mut http, mut sandbox) = (None, false);
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "--http" => http = Some(args.value(&name, value)?),
                "--token" => config.token = Some(args.value(&name, value)?),
                "--root" => config.root = Some(args.value(&name, value)?.into()),
                "--timeout" => {
                    config.timeout = Duration::from_secs(args.number(&name, value)? as u64)
                }
                "--sandbox" | "--allow-write" | "--allow-network" => {
                    args.flag(&name, value)?;
                    match name.as_str() {
                        "--sandbox" => sandbox = true,
                        "--allow-write" => config.allow_write = true,
                        _ => config.allow_network = true,
                    }
                }
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(input) => return Err(args.extra(&input)),
        }
    }
    if sandbox {
        config.root = None;
    }
    let fail = |error: std::io::Error| Error::App(format!("weavon mcp: {error}").into());
    let server = McpServer::new(config).map_err(fail)?;
    let Some(addr) = http else {
        run_mcp_stdio(&server).map_err(fail)?;
        return Ok(0);
    };
    if !weavon_server::sse::is_loopback_authority(&addr) {
        return Err(Error::Option(
            format!("weavon mcp: --http needs a loopback address, not '{addr}'").into(),
        ));
    }
    let handle = bind_mcp_http(server, &addr).map_err(fail)?;
    super::document::note(&format!(
        "weavon mcp: listening on http://{}/mcp",
        handle.local_addr()
    ));
    handle.wait();
    Ok(0)
}

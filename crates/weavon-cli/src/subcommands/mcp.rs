//! `weavon mcp`: the Model Context Protocol server.

use weavon::Result;

#[cfg(not(feature = "server"))]
#[inline(never)]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(crate::app_err("weavon mcp needs the `server` feature"))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use std::num::NonZeroU64;
    use std::time::Duration;
    use weavon::memory::MemoryLimit;
    use weavon_server::mcp::{MAX_INPUT_MIB, McpConfig, McpServer, bind_mcp_http, run_mcp_stdio};
    use weavon_server::worker::Isolation;

    use super::args::{Arg, Args};

    const KNOWN: &str =
        "http token root sandbox allow-write allow-network timeout max-input max-memory help";
    let mut args = Args::new("mcp", KNOWN, arguments);
    let mut config = McpConfig {
        root: Some(".".into()),
        token: std::env::var("WEAVON_MCP_TOKEN")
            .ok()
            .filter(|t| !t.is_empty()),
        ..McpConfig::default()
    };
    let (mut http, mut sandbox, mut max_memory) = (None, false, None);
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "--http" => http = Some(args.value(&name, value)?),
                "--token" => {
                    let token = args.value(&name, value)?;
                    if token.trim().is_empty() {
                        return Err(crate::opt_err("weavon mcp: --token cannot be empty"));
                    }
                    config.token = Some(token);
                }
                "--root" => config.root = Some(args.value(&name, value)?.into()),
                "--timeout" => {
                    config.timeout = Duration::from_secs(args.number(&name, value)? as u64)
                }
                "--max-input" => {
                    let mebibytes = args.number(&name, value)? as u64;
                    if mebibytes == 0 {
                        return Err(crate::opt_err("weavon mcp: --max-input must be 1 or more"));
                    }
                    if mebibytes > MAX_INPUT_MIB {
                        return Err(crate::opt_err_fmt(format_args!(
                            "weavon mcp: --max-input must be at most {MAX_INPUT_MIB}, the largest value whose limits fit in memory"
                        )));
                    }
                    config.max_input = mebibytes << 20;
                }
                "--max-memory" => {
                    let mebibytes =
                        NonZeroU64::new(args.number(&name, value)? as u64).ok_or_else(|| {
                            crate::opt_err("weavon mcp: --max-memory must be 1 or more")
                        })?;
                    max_memory = Some(MemoryLimit::from_mib(mebibytes));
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
    let fail = |error: std::io::Error| crate::app_err_fmt(format_args!("weavon mcp: {error}"));
    config.isolation = Isolation::Children {
        program: std::env::current_exe().map_err(fail)?,
        limit: max_memory.unwrap_or_else(|| MemoryLimit::for_input(config.max_input)),
    };
    let root_label = config
        .root
        .as_ref()
        .map(|path| {
            std::fs::canonicalize(path)
                .unwrap_or_else(|_| path.clone())
                .display()
                .to_string()
        })
        .unwrap_or_else(|| "none (--sandbox)".to_owned());
    let has_token = config.token.is_some();
    let auth_label = if has_token { "bearer" } else { "off" };
    let server = McpServer::new(config).map_err(fail)?;
    let Some(addr) = http else {
        run_mcp_stdio(&server).map_err(fail)?;
        return Ok(0);
    };
    if !weavon_server::sse::is_loopback_authority(&addr) {
        return Err(crate::opt_err_fmt(format_args!(
            "weavon mcp: --http needs a loopback address, not '{addr}'"
        )));
    }
    let handle = bind_mcp_http(server, &addr).map_err(fail)?;
    super::document::note(&format!(
        "weavon mcp: listening on http://{}/mcp",
        handle.local_addr()
    ));
    super::document::note(&format!("weavon mcp: root={root_label} auth={auth_label}"));
    if !has_token {
        super::document::note(
            "weavon mcp: warning: no auth token set; local processes can read files under root (set WEAVON_MCP_TOKEN or pass --sandbox)",
        );
    }
    handle.wait();
    Ok(0)
}

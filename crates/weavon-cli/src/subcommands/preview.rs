//! `weavon preview`: the live preview server.

use weavon::Result;

/// The `--format` value of `preview` and `lsp`.
#[cfg(feature = "server")]
#[derive(Clone, Copy)]
pub(super) struct Format(pub(super) weavon_server::PreviewFormat);

#[cfg(feature = "server")]
impl Default for Format {
    fn default() -> Self {
        Format(weavon_server::PreviewFormat::Html)
    }
}

#[cfg(feature = "server")]
impl Format {
    pub(super) fn parse(value: &str) -> Result<Self> {
        weavon_server::PreviewFormat::parse(value)
            .map(Format)
            .ok_or_else(|| {
                crate::opt_err_fmt(format_args!(
                    "unknown preview format '{value}': use html, slides or pdf"
                ))
            })
    }
}

#[cfg(not(feature = "server"))]
#[inline(never)]
pub(super) fn run(_arguments: &[String]) -> Result<i32> {
    Err(crate::app_err("weavon preview needs the `server` feature"))
}

#[cfg(feature = "server")]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::thread;

    use weavon_server::preview::{PreviewConfig, start_preview};

    use super::args::{Arg, Args};

    const KNOWN: &str = "from format port open help";
    let mut args = Args::new("preview", KNOWN, arguments);
    let (mut input, mut from, mut format, mut port, mut open) =
        (None, None, Format::default(), 0, false);
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "-f" | "--from" => from = Some(args.value(&name, value)?),
                "--format" => format = Format::parse(&args.value(&name, value)?)?,
                "--port" => port = args.number(&name, value)?,
                "--open" => {
                    args.flag(&name, value)?;
                    open = true;
                }
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(path) if input.is_none() => input = Some(path),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    let Some(input) = input else {
        return Err(crate::opt_err(
            "weavon preview: give a FILE.\nTry weavon preview --help for more information.",
        ));
    };
    let input_path = PathBuf::from(&input);
    if !input_path.is_file() {
        return Err(weavon::error::io_error(
            &input,
            "withBinaryFile",
            &std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
    }
    let doc_dir = input_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let canonical_doc_dir = std::fs::canonicalize(doc_dir).map_err(|error| {
        weavon::error::io_error(&doc_dir.to_string_lossy(), "canonicalize", &error)
    })?;
    #[cfg(unix)]
    let doc_dir_fd = open_doc_dir_fd(&canonical_doc_dir).map_err(|error| {
        weavon::error::io_error(&canonical_doc_dir.to_string_lossy(), "open", &error)
    })?;

    // Start the underlying preview watcher/renderer on an internal loopback port,
    // then expose the user-facing loopback listener that serves confined local
    // assets, updates CSP `img-src 'self' data:`, injects readable default CSS,
    // and avoids duplicate WebSocket + EventSource reload subscriptions.
    let backend = start_preview(PreviewConfig {
        input: Some(input_path),
        from,
        format: format.0,
        addr: "127.0.0.1:0".to_owned(),
    })
    .map_err(|error| crate::app_err_fmt(format_args!("weavon preview: {error}")))?;
    let backend_addr = backend.local_addr();

    let listener = TcpListener::bind(format!("127.0.0.1:{port}"))
        .map_err(|error| crate::app_err_fmt(format_args!("weavon preview: {error}")))?;
    let local_addr = listener
        .local_addr()
        .map_err(|error| crate::app_err_fmt(format_args!("weavon preview: {error}")))?;
    let url = format!("http://{local_addr}/");
    super::document::note(&weavon_data::concat4(
        "weavon preview: ",
        &input,
        " at ",
        &url,
    ));
    if open {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(opener).arg(&url).spawn();
    }

    let state = Arc::new(ProxyState {
        backend_addr,
        #[cfg(unix)]
        doc_dir_fd,
        #[cfg(not(unix))]
        doc_dir: canonical_doc_dir,
        format: format.0,
        active_threads: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    });
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        let Some(slot) = ThreadSlot::try_acquire(&state.active_threads) else {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            continue;
        };
        let state = Arc::clone(&state);
        let _ = thread::Builder::new()
            .name("weavon-preview-proxy".to_owned())
            .stack_size(WRAPPER_THREAD_STACK_BYTES)
            .spawn(move || {
                let _slot = slot;
                handle_connection(stream, &state);
            });
    }
    drop(backend);
    Ok(0)
}

#[cfg(feature = "server")]
struct ProxyState {
    backend_addr: std::net::SocketAddr,
    #[cfg(unix)]
    doc_dir_fd: std::os::fd::OwnedFd,
    #[cfg(not(unix))]
    doc_dir: std::path::PathBuf,
    format: weavon_server::PreviewFormat,
    active_threads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(feature = "server")]
struct ThreadSlot {
    active: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(feature = "server")]
impl ThreadSlot {
    fn try_acquire(active: &std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Option<Self> {
        use std::sync::atomic::Ordering;

        let mut current = active.load(Ordering::Acquire);
        loop {
            if current >= MAX_WRAPPER_THREADS {
                return None;
            }
            match active.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Some(Self {
                        active: std::sync::Arc::clone(active),
                    });
                }
                Err(observed) => current = observed,
            }
        }
    }
}

#[cfg(feature = "server")]
impl Drop for ThreadSlot {
    fn drop(&mut self) {
        self.active
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

#[cfg(feature = "server")]
const MAX_WRAPPER_THREADS: usize = 64;
#[cfg(feature = "server")]
const WRAPPER_THREAD_STACK_BYTES: usize = 8 << 20;
#[cfg(feature = "server")]
const REQUEST_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);
#[cfg(feature = "server")]
const CLIENT_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
#[cfg(feature = "server")]
const MAX_REQUEST_HEAD_BYTES: usize = 64 << 10;
#[cfg(feature = "server")]
const MAX_ASSET_BYTES: u64 = 64 << 20;
#[cfg(feature = "server")]
const MAX_CONTENT_BYTES: usize = 64 << 20;

#[cfg(feature = "server")]
const DEFAULT_CONTENT_CSS: &str = "\
:root{color-scheme:light dark;--bg:#ffffff;--fg:#1f2937;--muted:#6b7280;--border:#e5e7eb;--code-bg:#f8fafc;--accent:#2563eb}\
@media(prefers-color-scheme:dark){:root{--bg:#0f172a;--fg:#e2e8f0;--muted:#94a3b8;--border:#1e293b;--code-bg:#1e293b;--accent:#60a5fa}}\
*{box-sizing:border-box}\
body{margin:0 auto;max-width:74ch;padding:2rem 1.5rem 4rem;background:var(--bg);color:var(--fg);font:16px/1.68 system-ui,-apple-system,'Segoe UI',Roboto,sans-serif;text-rendering:optimizeLegibility}\
h1,h2,h3,h4,h5,h6{line-height:1.25;margin:1.6em 0 .6em;font-weight:650}\
h1{font-size:2rem;margin-top:0;padding-bottom:.35rem;border-bottom:1px solid var(--border)}\
h2{font-size:1.45rem}\
h3{font-size:1.2rem}\
p,ul,ol,blockquote,pre,table,figure{margin:0 0 1rem}\
a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}\
img,svg{max-width:100%;height:auto}\
code{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:.9em;background:var(--code-bg);padding:.12em .35em;border-radius:4px}\
pre{background:var(--code-bg);border:1px solid var(--border);border-radius:6px;padding:.9rem 1rem;overflow-x:auto}\
pre code{background:transparent;padding:0}\
blockquote{border-left:4px solid var(--border);padding:.1rem 0 .1rem 1rem;color:var(--muted)}\
table{border-collapse:collapse;width:100%;font-size:.94rem}\
th,td{border:1px solid var(--border);padding:.45rem .65rem;text-align:left}\
th{background:var(--code-bg);font-weight:600}\
hr{border:0;border-top:1px solid var(--border);margin:1.75rem 0}\
";

#[cfg(feature = "server")]
const PREVIEW_SHELL_TEMPLATE: &str = "\
<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>Weavon preview</title>\
<style>\
html,body{margin:0;height:100%;background:#f8fafc;color:#1e293b;font:12px/1.4 system-ui,-apple-system,sans-serif}\
#wv-toolbar{height:32px;padding:0 12px;display:flex;align-items:center;gap:10px;background:#f8fafc;border-bottom:1px solid #e2e8f0;color:#475569;box-sizing:border-box}\
#wv-sync-toggle{border:1px solid #cbd5e1;background:#fff;color:#334155;border-radius:4px;padding:2px 8px;font:inherit;cursor:pointer}\
#wv-sync-toggle:hover{background:#f1f5f9}\
iframe{display:block;border:0;width:100%;height:__HEIGHT__;background:#fff}\
</style></head>\
<body>__TOOLBAR____FRAME__<script>const F='__FMT__';__SCRIPT__</script></body></html>";

/// Single live-reload client: connects via WebSocket and falls back to
/// EventSource ONLY if WebSocket fails to connect (never subscribing to both
/// channels simultaneously, and deduplicating reload versions).
#[cfg(feature = "server")]
const PREVIEW_SCRIPT: &str = "\
(()=>{const f=document.getElementById('preview-frame'),u=F=='pdf'?'/document.pdf':'/content',tb=document.getElementById('wv-sync-toggle'),st=document.getElementById('wv-line-status');\
let syncOn=true,suppressUntil=0,scrollTimer=null,lastSent='',lastVersion=-1;\
if(tb)tb.addEventListener('click',()=>{syncOn=!syncOn;tb.textContent=syncOn?'Sync: ON':'Sync: OFF';tb.setAttribute('aria-pressed',String(syncOn))});\
const setLine=l=>{if(st)st.textContent='Line '+l};\
const sendCursor=(line,endLine,jump)=>{if(!syncOn&&!jump)return;if(!jump&&Date.now()<suppressUntil)return;const key=line+':'+endLine+':'+(jump?1:0);if(!jump&&key===lastSent)return;lastSent=key;setLine(line);fetch('/cursor',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({line:line,endLine:endLine,source:'preview',jump:Boolean(jump)})}).catch(()=>{})};\
const scrollToLine=line=>{if(!syncOn||!line)return;suppressUntil=Date.now()+400;setLine(line);try{const doc=f.contentDocument,win=f.contentWindow;if(doc&&win){const els=Array.from(doc.querySelectorAll('[data-source-line]'));let best=null;for(const el of els){const s=parseInt(el.getAttribute('data-source-line'),10),e=parseInt(el.getAttribute('data-source-line-end')||s,10);if(s<=line&&line<=e){best={el,s,e};break}if(s<=line)best={el,s,e}}if(best){const span=Math.max(1,best.e-best.s),ratio=Math.max(0,Math.min(1,(line-best.s)/span)),rect=best.el.getBoundingClientRect(),top=rect.top+win.scrollY+ratio*rect.height;win.scrollTo({top:Math.max(0,top),behavior:'smooth'});return}}}catch(_){}fetch('/sourcemap').then(r=>r.ok?r.json():null).then(sm=>{if(!sm||!sm.blocks)return;let m=null;for(const b of sm.blocks){if(b.startLine<=line&&line<=b.endLine){m=b;break}if(b.startLine<=line)m=b}if(m&&m.id&&!m.id.startsWith('wv-block-'))setLine(line+' (#'+m.id+')')}).catch(()=>{})};\
const bindFrame=()=>{if(F==='pdf')return;try{const doc=f.contentDocument,win=f.contentWindow;if(!doc||!win)return;const els=Array.from(doc.querySelectorAll('[data-source-line]'));if(!els.length)return;const visible=new Set();const reportVisible=()=>{if(Date.now()<suppressUntil)return;let minL=Infinity,maxL=0;const pool=visible.size?Array.from(visible):els;for(const el of pool){const r=el.getBoundingClientRect();if(r.bottom>0&&r.top<win.innerHeight){const s=parseInt(el.getAttribute('data-source-line'),10),e=parseInt(el.getAttribute('data-source-line-end')||s,10);if(s<minL)minL=s;if(e>maxL)maxL=e}}if(minL!==Infinity)sendCursor(minL,Math.max(minL,maxL),false)};if(typeof IntersectionObserver!=='undefined'){const io=new IntersectionObserver(entries=>{for(const en of entries){if(en.isIntersecting)visible.add(en.target);else visible.delete(en.target)}reportVisible()},{root:null,threshold:0.05});for(const el of els)io.observe(el)}win.addEventListener('scroll',()=>{if(Date.now()<suppressUntil)return;if(scrollTimer)clearTimeout(scrollTimer);scrollTimer=setTimeout(reportVisible,80)},{passive:true});doc.addEventListener('click',e=>{if(!e.altKey&&!e.metaKey)return;const t=e.target&&e.target.closest?e.target.closest('[data-source-line]'):null;if(!t)return;e.preventDefault();const s=parseInt(t.getAttribute('data-source-line'),10),end=parseInt(t.getAttribute('data-source-line-end')||s,10);if(s>=1)sendCursor(s,Math.max(s,end),true)})}catch(_){}};\
f.addEventListener('load',bindFrame);\
const handleMsg=d=>{if(d.type==='reload'){if(typeof d.version==='number'&&d.version===lastVersion)return;if(typeof d.version==='number')lastVersion=d.version;f.src=u+'?v='+d.version}else if(d.type==='scroll')scrollToLine(d.line)};\
let sseStarted=false;\
const startSse=()=>{if(sseStarted||typeof EventSource==='undefined')return;sseStarted=true;const es=new EventSource('/events');es.addEventListener('reload',e=>{try{handleMsg(JSON.parse(e.data))}catch(_){}});es.addEventListener('scroll',e=>{try{handleMsg(JSON.parse(e.data))}catch(_){}})};\
const startWs=()=>{if(typeof WebSocket==='undefined'){startSse();return}let opened=false;const ws=new WebSocket('ws://'+location.host+'/ws');ws.onopen=()=>{opened=true};ws.onmessage=e=>{try{handleMsg(JSON.parse(e.data))}catch(_){}};ws.onerror=()=>{if(!opened){ws.close();startSse()}};ws.onclose=()=>{if(opened)setTimeout(startWs,500);else startSse()}};\
startWs()})();";

#[cfg(feature = "server")]
fn shell_html(format: weavon_server::PreviewFormat) -> String {
    use weavon_server::PreviewFormat;
    let (fmt, frame, toolbar, height) = match format {
        PreviewFormat::Html => (
            "html",
            r#"<iframe id="preview-frame" sandbox="allow-same-origin" src="/content"></iframe>"#,
            r#"<div id="wv-toolbar"><button id="wv-sync-toggle" type="button" aria-pressed="true">Sync: ON</button><span id="wv-line-status">Line 1</span></div>"#,
            "calc(100% - 32px)",
        ),
        PreviewFormat::Slides => (
            "slides",
            r#"<iframe id="preview-frame" sandbox="allow-scripts" src="/content"></iframe>"#,
            "",
            "100%",
        ),
        PreviewFormat::Pdf => (
            "pdf",
            r#"<iframe id="preview-frame" src="/document.pdf"></iframe>"#,
            "",
            "100%",
        ),
    };
    PREVIEW_SHELL_TEMPLATE
        .replace("__HEIGHT__", height)
        .replace("__TOOLBAR__", toolbar)
        .replace("__FRAME__", frame)
        .replace("__FMT__", fmt)
        .replace("__SCRIPT__", PREVIEW_SCRIPT)
}

#[cfg(feature = "server")]
#[derive(Debug)]
struct ParsedHead {
    method: String,
    target: String,
    version: String,
    headers: Vec<(String, String)>,
    extra: Vec<u8>,
}

#[cfg(feature = "server")]
fn read_request_head(
    stream: &mut std::net::TcpStream,
    deadline: std::time::Instant,
) -> std::io::Result<Option<ParsedHead>> {
    use std::io::Read as _;
    use std::time::Instant;

    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= MAX_REQUEST_HEAD_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "request header too large",
            ));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "request header deadline exceeded",
            ));
        };
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "request header deadline exceeded",
            ));
        }
        let _ = stream.set_read_timeout(Some(remaining));
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head_str = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let extra = buf[head_end + 4..].to_vec();
    let mut lines = head_str.split("\r\n");
    let Some(req_line) = lines.next() else {
        return Ok(None);
    };
    let mut parts = req_line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(None);
    };
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    Ok(Some(ParsedHead {
        method: method.to_owned(),
        target: target.to_owned(),
        version: version.to_owned(),
        headers,
        extra,
    }))
}

#[cfg(feature = "server")]
fn is_local_request(headers: &[(String, String)]) -> bool {
    let mut hosts = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("host"))
        .map(|(_, v)| v.trim());
    let Some(host) = hosts.next() else {
        return false;
    };
    if hosts.next().is_some() {
        return false;
    }
    if !weavon_server::sse::is_loopback_origin(&weavon_data::concat2("http://", host)) {
        return false;
    }
    let origins = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("origin"))
        .map(|(_, v)| v.trim());
    weavon_server::sse::local_request(Some(host), origins)
}

#[cfg(feature = "server")]
fn write_http_response(
    out: &mut impl std::io::Write,
    status: u16,
    headers: &[(&str, &str)],
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        502 => "Bad Gateway",
        _ => "Error",
    };
    write!(out, "HTTP/1.1 {status} {reason}\r\n")?;
    for (k, v) in headers {
        write!(out, "{k}: {v}\r\n")?;
    }
    write!(
        out,
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    out.write_all(body)?;
    out.flush()
}

#[cfg(feature = "server")]
fn handle_connection(mut client: std::net::TcpStream, state: &ProxyState) {
    let deadline = std::time::Instant::now() + REQUEST_DEADLINE;
    let _ = client.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT));
    let Ok(Some(req)) = read_request_head(&mut client, deadline) else {
        return;
    };
    if !is_local_request(&req.headers) {
        let _ = write_http_response(&mut client, 403, &[], b"forbidden origin");
        return;
    }
    let path = req.target.split('?').next().unwrap_or("/");
    match (req.method.as_str(), path) {
        ("GET", "/") => {
            let body = shell_html(state.format);
            let _ = write_http_response(
                &mut client,
                200,
                &[
                    ("Content-Type", "text/html; charset=utf-8"),
                    ("X-Content-Type-Options", "nosniff"),
                ],
                body.as_bytes(),
            );
        }
        ("GET", "/content") => {
            proxy_content(&mut client, &req, state);
        }
        (
            "GET",
            "/ws" | "/events" | "/cursor/events" | "/sourcemap" | "/cursor" | "/document.pdf",
        )
        | ("POST", "/sync" | "/scroll" | "/cursor") => {
            proxy_passthrough(client, &req, state, deadline);
        }
        ("GET", asset_path) => {
            serve_local_asset(&mut client, asset_path, state);
        }
        _ => {
            let _ = write_http_response(&mut client, 404, &[], b"not found");
        }
    }
}

#[cfg(feature = "server")]
fn proxy_content(client: &mut std::net::TcpStream, req: &ParsedHead, state: &ProxyState) {
    use std::io::{Read as _, Write as _};
    use std::time::Duration;

    let Ok(mut upstream) = std::net::TcpStream::connect(state.backend_addr) else {
        let _ = write_http_response(client, 502, &[], b"preview backend unavailable");
        return;
    };
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = upstream.set_write_timeout(Some(Duration::from_secs(10)));
    let upstream_req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        req.target, state.backend_addr
    );
    if upstream.write_all(upstream_req.as_bytes()).is_err() {
        let _ = write_http_response(client, 502, &[], b"preview backend write failed");
        return;
    }
    let mut raw = Vec::new();
    let _ = upstream
        .take(MAX_CONTENT_BYTES as u64)
        .read_to_end(&mut raw);
    let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        let _ = write_http_response(client, 502, &[], b"invalid preview backend response");
        return;
    };
    let head = String::from_utf8_lossy(&raw[..split]);
    let body_raw = String::from_utf8_lossy(&raw[split + 4..]).into_owned();

    let mut status_code = 200u16;
    let mut out_headers: Vec<(String, String)> = Vec::new();
    for (idx, line) in head.split("\r\n").enumerate() {
        if idx == 0 {
            if let Some(code) = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()) {
                status_code = code;
            }
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.eq_ignore_ascii_case("content-length") || key.eq_ignore_ascii_case("connection") {
            continue;
        }
        if key.eq_ignore_ascii_case("content-security-policy") {
            let updated = val.replace("img-src data:;", "img-src 'self' data:;");
            out_headers.push((key.to_owned(), updated));
        } else {
            out_headers.push((key.to_owned(), val.to_owned()));
        }
    }

    let final_body = if state.format == weavon_server::PreviewFormat::Html {
        inject_content_css(&body_raw)
    } else {
        body_raw
    };

    let header_refs: Vec<(&str, &str)> = out_headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let _ = write_http_response(client, status_code, &header_refs, final_body.as_bytes());
}

#[cfg(feature = "server")]
fn inject_content_css(html: &str) -> String {
    let trimmed = html.trim_start();
    if trimmed.starts_with("<!DOCTYPE")
        || trimmed.starts_with("<!doctype")
        || trimmed.starts_with("<html")
    {
        if let Some(pos) = html.find("</head>") {
            let mut out = String::with_capacity(html.len() + DEFAULT_CONTENT_CSS.len() + 20);
            out.push_str(&html[..pos]);
            out.push_str("<style>");
            out.push_str(DEFAULT_CONTENT_CSS);
            out.push_str("</style>");
            out.push_str(&html[pos..]);
            return out;
        }
        return html.to_owned();
    }
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{DEFAULT_CONTENT_CSS}</style></head><body>{html}</body></html>"
    )
}

#[cfg(feature = "server")]
fn proxy_passthrough(
    mut client: std::net::TcpStream,
    req: &ParsedHead,
    state: &ProxyState,
    deadline: std::time::Instant,
) {
    use std::io::{Read as _, Write as _};
    use std::net::Shutdown;
    use std::thread;
    use std::time::{Duration, Instant};

    let backend_addr = state.backend_addr;
    let Ok(mut upstream) = std::net::TcpStream::connect(backend_addr) else {
        let _ = write_http_response(&mut client, 502, &[], b"preview backend unavailable");
        return;
    };
    let _ = upstream.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT));

    let mut head = format!("{} {} {}\r\n", req.method, req.target, req.version);
    head.push_str(&format!("Host: {backend_addr}\r\n"));
    let mut is_upgrade = false;
    let mut content_length: usize = 0;
    for (k, v) in &req.headers {
        if k.eq_ignore_ascii_case("host") {
            continue;
        }
        if k.eq_ignore_ascii_case("upgrade") && v.eq_ignore_ascii_case("websocket") {
            is_upgrade = true;
        }
        if k.eq_ignore_ascii_case("content-length")
            && let Ok(len) = v.parse::<usize>()
        {
            content_length = len;
        }
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    if upstream.write_all(head.as_bytes()).is_err() {
        return;
    }
    if !req.extra.is_empty() && upstream.write_all(&req.extra).is_err() {
        return;
    }

    let is_sse = req.target.starts_with("/events") || req.target.starts_with("/cursor/events");
    if is_upgrade {
        let Some(pump_slot) = ThreadSlot::try_acquire(&state.active_threads) else {
            let _ = write_http_response(&mut client, 502, &[], b"preview proxy busy");
            return;
        };
        let _ = client.set_read_timeout(None);
        let _ = upstream.set_read_timeout(None);
        let (Ok(mut c_read), Ok(mut u_write)) = (client.try_clone(), upstream.try_clone()) else {
            return;
        };
        let Ok(pump) = thread::Builder::new()
            .name("weavon-preview-ws".to_owned())
            .stack_size(WRAPPER_THREAD_STACK_BYTES)
            .spawn(move || {
                let _slot = pump_slot;
                let _ = std::io::copy(&mut c_read, &mut u_write);
                let _ = u_write.shutdown(Shutdown::Write);
            })
        else {
            return;
        };
        let _ = std::io::copy(&mut upstream, &mut client);
        let _ = client.shutdown(Shutdown::Both);
        let _ = pump.join();
        return;
    }

    if is_sse {
        let _ = client.set_read_timeout(None);
        let _ = upstream.set_read_timeout(None);
        let _ = std::io::copy(&mut upstream, &mut client);
        let _ = client.shutdown(Shutdown::Both);
        return;
    }

    // Standard HTTP request/response: forward any remaining request body bytes
    // within the request deadline, then stream the upstream response back to the client.
    let _ = upstream.set_read_timeout(Some(Duration::from_secs(15)));
    if content_length > req.extra.len() {
        let mut remaining_bytes = content_length - req.extra.len();
        let mut buf = [0u8; 4096];
        while remaining_bytes > 0 {
            let Some(remaining_time) = deadline.checked_duration_since(Instant::now()) else {
                let _ = client.shutdown(Shutdown::Both);
                return;
            };
            if remaining_time.is_zero() {
                let _ = client.shutdown(Shutdown::Both);
                return;
            }
            let _ = client.set_read_timeout(Some(remaining_time));
            let want = remaining_bytes.min(buf.len());
            match client.read(&mut buf[..want]) {
                Ok(0) => break,
                Ok(n) => {
                    if upstream.write_all(&buf[..n]).is_err() {
                        return;
                    }
                    remaining_bytes -= n;
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    let _ = client.shutdown(Shutdown::Both);
                    return;
                }
            }
        }
    }
    let _ = upstream.flush();
    let _ = std::io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Both);
}

#[cfg(feature = "server")]
fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = *bytes.get(i + 1)?;
            let lo = *bytes.get(i + 2)?;
            let val = (hex_nibble(hi)? << 4) | hex_nibble(lo)?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(feature = "server")]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(feature = "server")]
fn asset_mime(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "svg" => Some("image/svg+xml"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "tif" | "tiff" => Some("image/tiff"),
        "css" => Some("text/css; charset=utf-8"),
        "woff" => Some("font/woff"),
        "woff2" => Some("font/woff2"),
        "ttf" => Some("font/ttf"),
        "otf" => Some("font/otf"),
        "pdf" => Some("application/pdf"),
        _ => None,
    }
}

#[cfg(all(feature = "server", unix))]
fn open_doc_dir_fd(canonical_doc_dir: &std::path::Path) -> std::io::Result<std::os::fd::OwnedFd> {
    use nix::fcntl::{OFlag, open};
    use nix::sys::stat::Mode;

    let dir_flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    open(canonical_doc_dir, dir_flags, Mode::empty()).map_err(std::io::Error::from)
}

#[cfg(feature = "server")]
fn parse_confined_segments(raw_path: &str) -> std::result::Result<(String, Vec<String>), u16> {
    let decoded = percent_decode_path(raw_path).ok_or(400u16)?;
    let rel = decoded.strip_prefix('/').unwrap_or(&decoded);
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(403);
    }
    let mut segments = Vec::new();
    for (idx, seg) in rel.split('/').enumerate() {
        if seg.is_empty() || seg == "." || seg == ".." || (idx == 0 && seg.contains(':')) {
            return Err(403);
        }
        segments.push(seg.to_owned());
    }
    let last = segments.last().cloned().ok_or(403u16)?;
    Ok((last, segments))
}

#[cfg(feature = "server")]
fn read_verified_asset_file(
    file: std::fs::File,
    last: &str,
) -> std::result::Result<(Vec<u8>, &'static str), u16> {
    use std::io::Read as _;

    let meta = file.metadata().map_err(|_| 404u16)?;
    if meta.is_dir() {
        return Err(404);
    }
    if !meta.is_file() {
        return Err(403);
    }
    let mime = asset_mime(std::path::Path::new(last)).ok_or(404u16)?;
    if meta.len() > MAX_ASSET_BYTES {
        return Err(403);
    }
    let mut bytes = Vec::new();
    file.take(MAX_ASSET_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| 404u16)?;
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err(403);
    }
    Ok((bytes, mime))
}

/// Opens and reads `raw_path` strictly inside an already-opened root directory
/// handle on Unix without reopening the root path, following symlinks, or
/// blocking on FIFOs or device nodes.
#[cfg(all(feature = "server", unix))]
fn open_and_read_confined_asset_fd(
    raw_path: &str,
    root_fd: std::os::fd::BorrowedFd<'_>,
) -> std::result::Result<(Vec<u8>, &'static str), u16> {
    use nix::errno::Errno;
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    use std::os::fd::AsFd as _;

    let (last, segments) = parse_confined_segments(raw_path)?;
    let step_flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    let mut owned_dir: Option<std::os::fd::OwnedFd> = None;
    for seg in &segments[..segments.len() - 1] {
        let parent = owned_dir.as_ref().map_or(root_fd, |fd| fd.as_fd());
        let next =
            openat(parent, seg.as_str(), step_flags, Mode::empty()).map_err(|err| match err {
                Errno::ELOOP => 403u16,
                Errno::ENOENT | Errno::ENOTDIR => 404u16,
                _ => 403u16,
            })?;
        owned_dir = Some(next);
    }
    let parent = owned_dir.as_ref().map_or(root_fd, |fd| fd.as_fd());
    let file_flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
    let open_leaf = || openat(parent, last.as_str(), file_flags, Mode::empty());
    let fd = match open_leaf() {
        Ok(fd) => fd,
        #[cfg(target_os = "macos")]
        Err(err) if err == Errno::from_raw(93) => {
            // Retry with O_NONBLOCK preserved so a FIFO swapped into place
            // before open can never block the worker thread.
            let mut result = Err(err);
            for _ in 0..2 {
                result = open_leaf();
                if !matches!(result, Err(e) if e == Errno::from_raw(93)) {
                    break;
                }
            }
            match result {
                Ok(fd) => fd,
                Err(Errno::ELOOP) => return Err(403),
                Err(Errno::ENOENT | Errno::ENOTDIR | Errno::EISDIR) => return Err(404),
                Err(_) => return Err(403),
            }
        }
        Err(Errno::ELOOP) => return Err(403),
        Err(Errno::ENOENT | Errno::ENOTDIR | Errno::EISDIR) => return Err(404),
        Err(_) => return Err(403),
    };
    let file = std::fs::File::from(fd);
    read_verified_asset_file(file, &last)
}

/// Opens and reads `raw_path` strictly inside `canonical_doc_dir` without
/// symlink-swap TOCTOU, blocking `..`, backslashes, NUL bytes, drive prefixes,
/// symlinks, non-regular files (directories, FIFOs, devices), and oversized files.
#[cfg(all(feature = "server", any(not(unix), test)))]
fn open_and_read_confined_asset(
    raw_path: &str,
    canonical_doc_dir: &std::path::Path,
) -> std::result::Result<(Vec<u8>, &'static str), u16> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd as _;
        let root_fd = open_doc_dir_fd(canonical_doc_dir).map_err(|_| 404u16)?;
        open_and_read_confined_asset_fd(raw_path, root_fd.as_fd())
    }

    #[cfg(not(unix))]
    {
        let (last, segments) = parse_confined_segments(raw_path)?;
        let mut candidate = canonical_doc_dir.to_path_buf();
        for (idx, seg) in segments.iter().enumerate() {
            candidate.push(seg);
            let lmeta = std::fs::symlink_metadata(&candidate).map_err(|_| 404u16)?;
            if lmeta.file_type().is_symlink() {
                return Err(403);
            }
            if idx + 1 == segments.len() {
                if lmeta.is_dir() {
                    return Err(404);
                }
                if !lmeta.file_type().is_file() {
                    return Err(403);
                }
            }
        }
        let canonical = std::fs::canonicalize(&candidate).map_err(|_| 404u16)?;
        if !canonical.starts_with(canonical_doc_dir) {
            return Err(403);
        }
        let file = std::fs::File::open(&canonical).map_err(|_| 404u16)?;
        read_verified_asset_file(file, &last)
    }
}

#[cfg(feature = "server")]
fn serve_local_asset(client: &mut std::net::TcpStream, raw_path: &str, state: &ProxyState) {
    #[cfg(unix)]
    let opened = {
        use std::os::fd::AsFd as _;
        open_and_read_confined_asset_fd(raw_path, state.doc_dir_fd.as_fd())
    };
    #[cfg(not(unix))]
    let opened = open_and_read_confined_asset(raw_path, &state.doc_dir);
    let (bytes, mime) = match opened {
        Ok(pair) => pair,
        Err(status) => {
            let msg = if status == 403 {
                b"forbidden".as_slice()
            } else {
                b"not found".as_slice()
            };
            let _ = write_http_response(client, status, &[], msg);
            return;
        }
    };
    let mut headers = vec![
        ("Content-Type", mime),
        ("X-Content-Type-Options", "nosniff"),
        ("Cache-Control", "no-cache"),
    ];
    if mime == "image/svg+xml" {
        headers.push((
            "Content-Security-Policy",
            "default-src 'none'; style-src 'unsafe-inline'",
        ));
    }
    let _ = write_http_response(client, 200, &headers, &bytes);
}

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::*;

    #[test]
    fn confined_asset_blocks_traversal_and_symlink_escapes() {
        let base = std::env::temp_dir().join(format!("weavon-preview-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let doc_dir = base.join("doc");
        let img_dir = doc_dir.join("img");
        std::fs::create_dir_all(&img_dir).unwrap();
        std::fs::write(img_dir.join("ok.png"), b"\x89PNG").unwrap();
        std::fs::write(base.join("secret.png"), b"\x89PNG").unwrap();
        let canonical = std::fs::canonicalize(&doc_dir).unwrap();

        assert!(open_and_read_confined_asset("/img/ok.png", &canonical).is_ok());
        assert_eq!(
            open_and_read_confined_asset("/../secret.png", &canonical),
            Err(403)
        );
        assert_eq!(
            open_and_read_confined_asset("/%2e%2e/secret.png", &canonical),
            Err(403)
        );
        assert_eq!(
            open_and_read_confined_asset("/img/missing.png", &canonical),
            Err(404)
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("secret.png"), doc_dir.join("sym.png")).unwrap();
            assert_eq!(
                open_and_read_confined_asset("/sym.png", &canonical),
                Err(403)
            );
            // Symlink staying inside doc_dir is also rejected on open (O_NOFOLLOW).
            std::os::unix::fs::symlink(img_dir.join("ok.png"), doc_dir.join("local_sym.png"))
                .unwrap();
            assert_eq!(
                open_and_read_confined_asset("/local_sym.png", &canonical),
                Err(403)
            );
            // Non-regular file (FIFO) is rejected immediately without blocking.
            let fifo = doc_dir.join("pipe.png");
            nix::unistd::mkfifo(
                &fifo,
                nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
            )
            .unwrap();
            assert_eq!(
                open_and_read_confined_asset("/pipe.png", &canonical),
                Err(403)
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn preview_shell_does_not_open_websocket_and_eventsource_simultaneously() {
        let html = shell_html(weavon_server::PreviewFormat::Html);
        assert!(
            html.contains(
                r#"<iframe id="preview-frame" sandbox="allow-same-origin" src="/content">"#
            )
        );
        assert!(!html.contains("allow-scripts"));
        // EventSource is only invoked inside startSse() fallback, never unconditionally alongside WebSocket.
        assert!(html.contains("const startSse="));
        assert!(html.contains("startWs()"));
        assert!(!html.contains("goWs();if(typeof EventSource"));
    }

    #[test]
    fn thread_slot_bounds_concurrency_and_releases_on_drop() {
        let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut slots = Vec::new();
        for _ in 0..MAX_WRAPPER_THREADS {
            slots.push(ThreadSlot::try_acquire(&active).expect("acquire slot"));
        }
        assert!(
            ThreadSlot::try_acquire(&active).is_none(),
            "concurrency must cap at MAX_WRAPPER_THREADS"
        );
        slots.pop();
        assert!(
            ThreadSlot::try_acquire(&active).is_some(),
            "dropping a slot must release capacity immediately"
        );
        drop(slots);
        assert_eq!(active.load(std::sync::atomic::Ordering::Acquire), 0);
    }

    #[test]
    fn local_request_requires_single_loopback_host_and_exact_loopback_origin() {
        let hdrs = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        assert!(is_local_request(&hdrs(&[("Host", "127.0.0.1:8080")])));
        assert!(is_local_request(&hdrs(&[
            ("Host", "localhost:3000"),
            ("Origin", "http://localhost:3000")
        ])));
        assert!(is_local_request(&hdrs(&[
            ("Host", "[::1]:8080"),
            ("Origin", "https://[::1]:8080")
        ])));
        // Missing Host must be rejected.
        assert!(!is_local_request(&hdrs(&[])));
        // Duplicate Host must be rejected.
        assert!(!is_local_request(&hdrs(&[
            ("Host", "127.0.0.1:8080"),
            ("Host", "127.0.0.1:8080")
        ])));
        assert!(!is_local_request(&hdrs(&[
            ("Host", "127.0.0.1:8080"),
            ("Host", "evil.example")
        ])));
        // Malformed Host must be rejected.
        assert!(!is_local_request(&hdrs(&[("Host", "127.0.0.1/evil")])));
        assert!(!is_local_request(&hdrs(&[("Host", "127.0.0.1@evil.com")])));
        assert!(!is_local_request(&hdrs(&[("Host", "evil.example:80")])));
        // Origin must match strict loopback origin grammar and not be duplicated.
        assert!(!is_local_request(&hdrs(&[
            ("Host", "127.0.0.1:8080"),
            ("Origin", "null")
        ])));
        assert!(!is_local_request(&hdrs(&[
            ("Host", "127.0.0.1:8080"),
            ("Origin", "http://127.0.0.1:8080/path")
        ])));
        assert!(!is_local_request(&hdrs(&[
            ("Host", "127.0.0.1:8080"),
            ("Origin", "http://127.0.0.1@evil.example")
        ])));
        assert!(!is_local_request(&hdrs(&[
            ("Host", "127.0.0.1:8080"),
            ("Origin", "http://127.0.0.1:8080"),
            ("Origin", "http://127.0.0.1:8080")
        ])));
    }

    #[test]
    fn read_request_head_enforces_total_deadline_against_slowloris() {
        use std::io::Write as _;
        use std::net::{TcpListener, TcpStream};
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client_thread = std::thread::spawn(move || {
            let mut client = TcpStream::connect(addr).unwrap();
            for _ in 0..20 {
                if client.write_all(b"X").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        });
        let (mut server, _) = listener.accept().unwrap();
        let started = Instant::now();
        let err = read_request_head(&mut server, started + Duration::from_millis(120)).unwrap_err();
        assert!(
            matches!(
                err.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ),
            "expected timeout, got {err:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "slowloris read took too long: {:?}",
            started.elapsed()
        );
        drop(server);
        let _ = client_thread.join();
    }

    #[cfg(unix)]
    #[test]
    fn pinned_root_fd_rejects_symlink_root_and_nonblocking_fifo() {
        use std::os::fd::AsFd as _;

        let base =
            std::env::temp_dir().join(format!("weavon-preview-root-fd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let doc_dir = base.join("doc");
        let img_dir = doc_dir.join("img");
        std::fs::create_dir_all(&img_dir).unwrap();
        std::fs::write(img_dir.join("ok.png"), b"\x89PNG").unwrap();

        let sym_root = base.join("doc_link");
        std::os::unix::fs::symlink(&doc_dir, &sym_root).unwrap();
        assert!(
            open_doc_dir_fd(&sym_root).is_err(),
            "open_doc_dir_fd must refuse symlink root"
        );

        let canonical = std::fs::canonicalize(&doc_dir).unwrap();
        let root_fd = open_doc_dir_fd(&canonical).unwrap();
        let (bytes, mime) =
            open_and_read_confined_asset_fd("/img/ok.png", root_fd.as_fd()).unwrap();
        assert_eq!(bytes, b"\x89PNG");
        assert_eq!(mime, "image/png");

        let fifo = doc_dir.join("pipe.png");
        nix::unistd::mkfifo(
            &fifo,
            nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
        )
        .unwrap();
        assert_eq!(
            open_and_read_confined_asset_fd("/pipe.png", root_fd.as_fd()),
            Err(403)
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}

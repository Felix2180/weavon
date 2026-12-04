//! The live preview server (`weavon preview`): HTTP and an RFC 6455
//! WebSocket on a loopback address.
//!
//! A watcher thread checks the modification time and the size of the input
//! and of its `x_include` files every 100 ms. After a change, the server
//! renders the document again and sends a `reload` message to each
//! WebSocket client. A client can send `scroll` messages, which the server
//! sends on to the other clients.
//!
//! The page at `/` is a frame for the rendered document at `/content`.
//! The frame is a sandbox, and `/content` has a strict content security
//! policy, so a script in the document never runs with the origin of the
//! page. Only slides get scripts (for reveal.js), in an opaque origin.

use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use weavon::pipeline::{PipelineOptions, convert_bytes};
use weavon::{
    ByteSpan, CompatMode, ConfiguredNativeHost, Context, FileId, NetworkPolicy, Output, SpanTable,
};

use crate::http::{Deadline, RequestReader};
use crate::sse::{self, ServeHandle};
use crate::ws;

/// The output of a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewFormat {
    /// An HTML page that updates its content in place.
    Html,
    /// A reveal.js slide show that reloads.
    Slides,
    /// A PDF from the embedded engine in a viewer frame.
    Pdf,
}

impl PreviewFormat {
    /// Reads `html`, `slides` or `pdf`.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "html" => Some(Self::Html),
            "slides" | "revealjs" => Some(Self::Slides),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Slides => "slides",
            Self::Pdf => "pdf",
        }
    }
}

/// The settings of a preview.
#[derive(Debug, Clone)]
pub struct PreviewConfig {
    /// The file to watch. `None` waits for [`PreviewHandle::update`].
    pub input: Option<PathBuf>,
    /// The input format. `None` sniffs the content.
    pub from: Option<String>,
    /// The output.
    pub format: PreviewFormat,
    /// The listen address, for example `127.0.0.1:0`.
    pub addr: String,
}

/// The server sends a ping after this time without a client frame.
const WS_PING: Duration = Duration::from_secs(30);
/// The server closes a WebSocket after this time without a client frame.
const WS_IDLE: Duration = Duration::from_secs(90);
/// The content security policy of a rendered document.
const DOCUMENT_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; sandbox";
/// The policy of slides: reveal.js runs, but has no network access of its
/// own and no origin.
const SLIDES_CSP: &str = "default-src 'none'; script-src 'unsafe-inline' https://unpkg.com; style-src 'unsafe-inline' https://unpkg.com; img-src data:; font-src data: https://unpkg.com; connect-src 'none'; sandbox allow-scripts";

#[derive(Default)]
struct Page {
    body: String,
    pdf: Vec<u8>,
    deps: Vec<PathBuf>,
}

/// A WebSocket client. The lock keeps the frames of two writers apart.
struct Client {
    stream: TcpStream,
    write: Mutex<()>,
}

impl Client {
    fn send(&self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        let _guard = lock(&self.write);
        ws::write_frame(&mut &self.stream, opcode, payload)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

struct State {
    config: PreviewConfig,
    page: Mutex<Page>,
    clients: Mutex<Vec<(u64, Arc<Client>)>>,
    next_client: AtomicU64,
    version: AtomicU64,
    stop: Arc<AtomicBool>,
}

/// A running preview server. Drop or [`PreviewHandle::shutdown`] stops it.
pub struct PreviewHandle {
    serve: Option<ServeHandle>,
    state: Arc<State>,
    watcher: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for PreviewHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PreviewHandle({})", self.local_addr())
    }
}

/// Starts a preview server and renders the input one time.
///
/// # Errors
///
/// The bind error of the address.
pub fn start_preview(config: PreviewConfig) -> io::Result<PreviewHandle> {
    let listener = TcpListener::bind(&config.addr)?;
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(State {
        config,
        page: Mutex::new(Page::default()),
        clients: Mutex::new(Vec::new()),
        next_client: AtomicU64::new(0),
        version: AtomicU64::new(0),
        stop: Arc::clone(&stop),
    });
    let mut stamps = state.rebuild();
    let handler_state = Arc::clone(&state);
    let serve = sse::serve(
        listener,
        stop,
        Arc::new(move |stream| handler_state.connection(stream)),
    )?;
    let watcher = state.config.input.is_some().then(|| {
        let state = Arc::clone(&state);
        thread::spawn(move || {
            while !state.stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(100));
                if state.stamps() != stamps {
                    stamps = state.rebuild();
                    state.reload();
                }
            }
        })
    });
    Ok(PreviewHandle {
        serve: Some(serve),
        state,
        watcher,
    })
}

impl PreviewHandle {
    /// Returns the address on which the server listens.
    pub fn local_addr(&self) -> SocketAddr {
        self.serve.as_ref().map_or_else(
            || SocketAddr::from(([127, 0, 0, 1], 0)),
            ServeHandle::local_addr,
        )
    }

    /// Returns the page URL.
    pub fn url(&self) -> String {
        format!("http://{}/", self.local_addr())
    }

    /// Returns the number of renders after the first one.
    pub fn version(&self) -> u64 {
        self.state.version.load(Ordering::Acquire)
    }

    /// Renders `text` and sends a reload to the clients, for an editor that
    /// pushes its buffer. `name` is the file path for relative includes.
    pub fn update(&self, name: &str, text: &str) {
        let page = self.state.render(name, text.as_bytes());
        self.state.set_page(page);
        self.state.reload();
    }

    /// Stops the server and waits for its threads.
    pub fn shutdown(self) {}

    /// Waits until the server stops.
    pub fn wait(mut self) {
        if let Some(serve) = self.serve.take() {
            serve.wait();
        }
    }
}

impl Drop for PreviewHandle {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Release);
        let clients = std::mem::take(&mut *lock(&self.state.clients));
        for (_, client) in clients {
            let _ = client.stream.shutdown(Shutdown::Both);
        }
        drop(self.serve.take());
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
    }
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &PathBuf) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl State {
    fn stamps(&self) -> Vec<Stamp> {
        let page = lock(&self.page);
        self.config
            .input
            .iter()
            .chain(&page.deps)
            .map(stamp)
            .collect()
    }

    /// Renders the input file and returns the stamps of the files it read.
    fn rebuild(&self) -> Vec<Stamp> {
        if let Some(input) = &self.config.input {
            let page = match std::fs::read(input) {
                Ok(bytes) => self.render(&input.to_string_lossy(), &bytes),
                Err(error) => error_page(&format!("{}: {error}", input.display())),
            };
            self.set_page(page);
        }
        self.stamps()
    }

    /// Keeps the files to watch of the last good render when a render fails.
    fn set_page(&self, mut page: Page) {
        let mut current = lock(&self.page);
        if page.pdf.is_empty() && page.deps.is_empty() {
            page.deps = std::mem::take(&mut current.deps);
        }
        *current = page;
    }

    fn render(&self, name: &str, bytes: &[u8]) -> Page {
        let mut cx = Context::new(Box::new(ConfiguredNativeHost::new(NetworkPolicy::Disabled)));
        cx.set_compat_mode(CompatMode::Native);
        cx.set_deadline(Instant::now().checked_add(Duration::from_secs(20)));
        let slides = self.config.format == PreviewFormat::Slides;
        let mut options =
            PipelineOptions::new(CompatMode::Native, if slides { "revealjs" } else { "html" });
        options.from.clone_from(&self.config.from);
        let deps = |files: Vec<String>| files.into_iter().map(PathBuf::from).collect();
        let result = match self.config.format {
            PreviewFormat::Pdf => {
                crate::mcp::pdf(bytes, name, &options, &mut cx).map(|(pdf, files)| Page {
                    pdf,
                    deps: deps(files),
                    body: String::new(),
                })
            }
            _ => {
                if slides
                    && let Err(error) =
                        crate::mcp::standalone(&mut options.writer_options, "revealjs", &mut cx)
                {
                    return error_page(&error);
                }
                convert_bytes(bytes, Some(name), &options, &mut cx).map(|result| {
                    let html = match result.output {
                        Output::Text(text) => text.into_string(),
                        Output::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    };
                    let source = String::from_utf8_lossy(bytes);
                    Page {
                        body: annotate(&html, &source),
                        deps: deps(result.included_files),
                        pdf: Vec::new(),
                    }
                })
            }
        };
        result.unwrap_or_else(|error| error_page(&error.to_string()))
    }

    fn reload(&self) {
        let version = self.version.fetch_add(1, Ordering::AcqRel) + 1;
        let message = format!(
            r#"{{"type":"reload","format":"{}","version":{version}}}"#,
            self.config.format.name()
        );
        self.broadcast(None, message.as_bytes());
    }

    /// Sends a text message to each client but `except`, and drops the
    /// clients that fail. The writes happen outside the lock of the list.
    fn broadcast(&self, except: Option<u64>, message: &[u8]) {
        let targets: Vec<(u64, Arc<Client>)> = lock(&self.clients)
            .iter()
            .filter(|(id, _)| Some(*id) != except)
            .map(|(id, client)| (*id, Arc::clone(client)))
            .collect();
        let failed: Vec<u64> = targets
            .into_iter()
            .filter(|(_, client)| client.send(ws::TEXT, message).is_err())
            .map(|(id, client)| {
                let _ = client.stream.shutdown(Shutdown::Both);
                id
            })
            .collect();
        if !failed.is_empty() {
            lock(&self.clients).retain(|(id, _)| !failed.contains(id));
        }
    }

    fn connection(&self, stream: TcpStream) {
        let mut reader = RequestReader::new(&stream, Deadline::new(Duration::from_secs(10)));
        let Ok(request) = reader.head(false) else {
            return;
        };
        let mut out = &stream;
        if !sse::local_request(request.header("host"), request.headers("origin")) {
            let _ = sse::write_response(&mut out, 403, &[], b"forbidden origin");
            return;
        }
        let nosniff = ("X-Content-Type-Options", "nosniff");
        let html = ("Content-Type", "text/html; charset=utf-8");
        let page = || lock(&self.page);
        let _ = match (
            request.method.as_str(),
            request.target.split('?').next().unwrap_or("/"),
        ) {
            ("GET", "/ws") => {
                let single = |name: &str| {
                    let mut iter = request
                        .headers
                        .iter()
                        .filter(|(k, _)| k == name)
                        .map(|(_, v)| v.as_str());
                    let first = iter.next()?;
                    iter.next().is_none().then_some(first)
                };
                let key = if request.http_1_1 {
                    ws::handshake_key(|name| match name {
                        "sec-websocket-key" | "sec-websocket-version" => single(name),
                        _ => request
                            .headers
                            .iter()
                            .find(|(k, _)| k == name)
                            .map(|(_, v)| v.as_str()),
                    })
                } else {
                    None
                };
                return match key {
                    Some(key) => self.websocket(&stream, key),
                    None => {
                        let _ = sse::write_response(&mut out, 400, &[], b"not a WebSocket upgrade");
                    }
                };
            }
            ("GET", "/") => {
                let body = shell(self.config.format);
                sse::write_response(&mut out, 200, &[html, nosniff], body.as_bytes())
            }
            ("GET", "/content") => {
                let body = page().body.clone();
                let csp = if self.config.format == PreviewFormat::Slides {
                    SLIDES_CSP
                } else {
                    DOCUMENT_CSP
                };
                let headers = [html, nosniff, ("Content-Security-Policy", csp)];
                sse::write_response(&mut out, 200, &headers, body.as_bytes())
            }
            ("GET", "/document.pdf") => {
                let (pdf, error) = {
                    let page = page();
                    (page.pdf.clone(), page.body.clone())
                };
                if pdf.is_empty() && !error.is_empty() {
                    let headers = [html, nosniff, ("Content-Security-Policy", DOCUMENT_CSP)];
                    sse::write_response(&mut out, 500, &headers, error.as_bytes())
                } else {
                    let headers = [("Content-Type", "application/pdf"), nosniff];
                    sse::write_response(&mut out, 200, &headers, &pdf)
                }
            }
            _ => sse::write_response(&mut out, 404, &[], b"not found"),
        };
    }

    /// Serves one WebSocket client until it closes, it stays silent for
    /// [`WS_IDLE`], or the server stops.
    fn websocket(&self, stream: &TcpStream, key: &str) {
        let Ok(writer) = stream.try_clone() else {
            return;
        };
        let _ = writer.set_write_timeout(Some(sse::WRITE_TIMEOUT));
        let client = Arc::new(Client {
            stream: writer,
            write: Mutex::new(()),
        });
        {
            let _guard = lock(&client.write);
            if io::Write::write_all(&mut &client.stream, ws::handshake_response(key).as_bytes())
                .is_err()
            {
                return;
            }
        }
        let id = self.next_client.fetch_add(1, Ordering::Relaxed);
        lock(&self.clients).push((id, Arc::clone(&client)));
        let mut messages = ws::MessageReader::default();
        let (mut seen, mut pinged) = (Instant::now(), Instant::now());
        let mut input = stream;
        while !self.stop.load(Ordering::Acquire) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            match stream.peek(&mut [0]) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if seen.elapsed() >= WS_IDLE {
                        break;
                    }
                    if pinged.elapsed() >= WS_PING {
                        pinged = Instant::now();
                        if client.send(ws::PING, b"").is_err() {
                            break;
                        }
                    }
                    continue;
                }
                Err(_) => break,
            }
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let Ok((opcode, payload)) = messages.read(&mut input, 64 << 10) else {
                break;
            };
            seen = Instant::now();
            if opcode == ws::TEXT {
                if payload.starts_with(br#"{"type":"scroll""#) {
                    self.broadcast(Some(id), &payload);
                }
                continue;
            }
            let answer = {
                let _guard = lock(&client.write);
                ws::answer_control(&mut &client.stream, opcode, &payload)
            };
            if !answer.unwrap_or(false) {
                break;
            }
        }
        lock(&self.clients).retain(|(c, _)| *c != id);
        let _ = stream.shutdown(Shutdown::Both);
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn error_page(message: &str) -> Page {
    Page {
        body: format!(r#"<pre class="wv-error">{}</pre>"#, escape(message)),
        ..Page::default()
    }
}

/// Adds a `data-wv-line` source line (from 1) to each HTML heading, in the
/// order of the Markdown headings of the source. A [`SpanTable`] holds the
/// source span of each heading.
fn annotate(html: &str, source: &str) -> String {
    let mut spans = SpanTable::new();
    for (index, heading) in crate::lsp::headings(source).iter().enumerate() {
        let (Ok(start), Ok(end)) = (u32::try_from(heading.start), u32::try_from(heading.end))
        else {
            break;
        };
        spans.insert(index, ByteSpan::new(FileId(0), start, end));
    }
    let mut out = String::with_capacity(html.len() + 24 * spans.len());
    let mut rest = html;
    let mut lines = spans.iter().map(|(_, span)| {
        source
            .get(..span.start as usize)
            .map_or(0, |s| s.matches('\n').count())
            + 1
    });
    while let Some(at) = rest.find("<h") {
        let tag = rest.as_bytes().get(at + 2..at + 4);
        out.push_str(&rest[..at + 2]);
        rest = &rest[at + 2..];
        if let Some(&[level @ b'1'..=b'6', b' ' | b'>']) = tag
            && let Some(line) = lines.next()
        {
            out.push(char::from(level));
            out.push_str(&format!(r#" data-wv-line="{line}""#));
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

const SCRIPT: &str = r#"(()=>{const f=document.getElementById('preview-frame'),u=F=='pdf'?'/document.pdf':'/content';const go=()=>{const s=new WebSocket('ws://'+location.host+'/ws');s.onmessage=e=>{const d=JSON.parse(e.data);if(d.type=='reload')f.src=u+'?v='+d.version};s.onclose=()=>setTimeout(go,500)};go()})();"#;

/// Returns the page for a format: a frame for the document and the script
/// that reloads the frame. The HTML frame is a sandbox without scripts;
/// the slide frame permits scripts in an opaque origin only.
fn shell(format: PreviewFormat) -> String {
    let frame = match format {
        PreviewFormat::Pdf => r#"<iframe id="preview-frame" src="/document.pdf"></iframe>"#,
        PreviewFormat::Slides => {
            r#"<iframe id="preview-frame" sandbox="allow-scripts" src="/content"></iframe>"#
        }
        PreviewFormat::Html => r#"<iframe id="preview-frame" sandbox src="/content"></iframe>"#,
    };
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Weavon preview</title><style>html,body{{margin:0;height:100%}}iframe{{display:block;border:0;width:100%;height:100vh}}</style></head><body>{frame}<script>const F='{}';{SCRIPT}</script></body></html>",
        format.name()
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn annotates_headings_with_source_lines() {
        let html = annotate(
            "<h1 id=\"a\">A</h1>\n<p>x</p>\n<h2>B</h2><hr>",
            "# A\n\nx\n\nB\n-\n",
        );
        assert_eq!(
            html,
            "<h1 data-wv-line=\"1\" id=\"a\">A</h1>\n<p>x</p>\n<h2 data-wv-line=\"5\">B</h2><hr>"
        );
    }

    fn get(addr: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn masked(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let mask = [9, 8, 7, 6];
        let mut frame = vec![(u8::from(fin) << 7) | opcode, 0x80 | payload.len() as u8];
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        frame
    }

    fn preview(format: PreviewFormat) -> PreviewHandle {
        start_preview(PreviewConfig {
            input: None,
            from: Some("markdown".into()),
            format,
            addr: "127.0.0.1:0".into(),
        })
        .unwrap()
    }

    #[test]
    fn serves_pages_and_refuses_foreign_hosts() {
        let handle = preview(PreviewFormat::Html);
        handle.update(
            "",
            "# Hello\n\n<script>alert(1)</script><img src=x onerror=alert(2)>\n",
        );
        assert_eq!(handle.version(), 1);
        let addr = handle.local_addr();
        let page = get(addr, "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        // The page holds a sandbox frame, never the document itself.
        assert!(
            page.contains(r#"<iframe id="preview-frame" sandbox src="/content">"#),
            "{page}"
        );
        assert!(!page.contains("Hello") && !page.contains("innerHTML"));
        let content = get(addr, "GET /content HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(content.contains("data-wv-line=\"1\"") && content.contains("Hello"));
        assert!(
            content.contains(&format!("Content-Security-Policy: {DOCUMENT_CSP}\r\n")),
            "{content}"
        );
        assert!(
            DOCUMENT_CSP.starts_with("default-src 'none';") && !DOCUMENT_CSP.contains("script-src")
        );
        assert!(
            get(addr, "GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n").starts_with("HTTP/1.1 403")
        );
        let twice = "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1\r\nOrigin: http://127.0.0.1\r\n\r\n";
        assert!(get(addr, twice).starts_with("HTTP/1.1 403"));
        handle.shutdown();
    }

    #[test]
    fn slides_run_only_in_an_opaque_origin() {
        let page = shell(PreviewFormat::Slides);
        assert!(page.contains(r#"sandbox="allow-scripts""#));
        assert!(!page.contains("allow-same-origin"));
        assert!(
            SLIDES_CSP.contains("connect-src 'none'")
                && SLIDES_CSP.ends_with("sandbox allow-scripts")
        );
    }

    #[test]
    fn a_pdf_error_shows_in_the_frame() {
        let handle = preview(PreviewFormat::Pdf);
        handle.update("", "# Title\n\nText.\n");
        let addr = handle.local_addr();
        let pdf = get(
            addr,
            "GET /document.pdf HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert!(
            pdf.starts_with("HTTP/1.1 200") && pdf.contains("%PDF"),
            "{}",
            &pdf[..pdf.len().min(200)]
        );
        handle.state.set_page(error_page("render <failed>"));
        let error = get(
            addr,
            "GET /document.pdf HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert!(
            error.starts_with("HTTP/1.1 500") && error.contains("render &lt;failed&gt;"),
            "{error}"
        );
    }

    #[test]
    fn a_websocket_needs_a_valid_handshake_and_keeps_fragments_across_a_ping() {
        let handle = preview(PreviewFormat::Html);
        let addr = handle.local_addr();
        let bad = "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: c2hvcnQ=\r\n\r\n";
        assert!(get(addr, bad).starts_with("HTTP/1.1 400"));
        let no_version = "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        assert!(get(addr, no_version).starts_with("HTTP/1.1 400"));

        let open = || {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            write!(stream, "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                assert_eq!(stream.read(&mut byte).unwrap(), 1);
                head.push(byte[0]);
            }
            assert!(head.starts_with(b"HTTP/1.1 101"));
            stream
        };
        let read_frame = |stream: &mut TcpStream| {
            let mut head = [0; 2];
            stream.read_exact(&mut head).unwrap();
            let mut payload = vec![0; usize::from(head[1] & 0x7F)];
            stream.read_exact(&mut payload).unwrap();
            (head[0] & 0x0F, payload)
        };
        let mut sender = open();
        let mut receiver = open();
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock(&handle.state.clients).len() < 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let mut frames = masked(ws::TEXT, false, br#"{"type":"scroll","#);
        frames.extend(masked(ws::PING, true, b"p"));
        frames.extend(masked(0, true, br#""line":3}"#));
        sender.write_all(&frames).unwrap();
        assert_eq!(read_frame(&mut sender), (ws::PONG, b"p".to_vec()));
        assert_eq!(
            read_frame(&mut receiver),
            (ws::TEXT, br#"{"type":"scroll","line":3}"#.to_vec())
        );
        // Shutdown closes each client socket.
        handle.shutdown();
        for stream in [&mut sender, &mut receiver] {
            let mut byte = [0];
            assert_eq!(stream.read(&mut byte).unwrap_or(0), 0);
        }
    }
}

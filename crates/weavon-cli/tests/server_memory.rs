//! The memory limit of `weavon server`: each conversion runs in a worker
//! process, a conversion over the limit gets `413` with the named error, and
//! the server goes on.

#![cfg(feature = "server")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "a failed command or socket operation stops the test"
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

const MEMORY_ERROR: &str =
    "The conversion needs more than 32 MiB of memory. Raise the limit with --max-memory.";

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `weavon server` with `options` and returns it with its address.
fn start(options: &[&str]) -> (Server, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_weavon"))
        .args(["server", "--port", "0"])
        .args(options)
        .env_remove("WEAVON_COMPAT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("weavon starts");
    let mut line = String::new();
    BufReader::new(child.stderr.take().expect("stderr is piped"))
        .read_line(&mut line)
        .expect("the server writes its address");
    let address = line
        .trim()
        .strip_prefix("Starting server on ")
        .and_then(|rest| rest.strip_suffix("..."))
        .unwrap_or_else(|| panic!("no address in {line:?}"))
        .to_owned();
    (Server(child), address)
}

/// Sends one request and returns the status and the body.
fn post(address: &str, target: &str, content_type: &str, body: &[u8]) -> (u16, String) {
    let mut stream = TcpStream::connect(address).expect("the server accepts");
    write!(
        stream,
        "POST {target} HTTP/1.1\r\nHost: localhost\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    stream.write_all(body).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let reply = String::from_utf8_lossy(&reply).into_owned();
    let (head, body) = reply.split_once("\r\n\r\n").unwrap_or((&reply, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or_else(|| panic!("no status in {head:?}"));
    (status, body.to_owned())
}

fn big_markdown() -> String {
    "Some *emphasis*, a [link](https://example.com) and `code` in a paragraph.\n\n".repeat(40_000)
}

fn pandoc_json(text: &str, to: &str) -> Vec<u8> {
    serde_json::json!({"text": text, "from": "markdown", "to": to})
        .to_string()
        .into_bytes()
}

#[test]
fn a_conversion_over_the_memory_limit_gets_413_and_the_server_goes_on() {
    let (mut server, address) = start(&["--max-memory", "32"]);
    let pid = server.0.id();
    let big = big_markdown();

    let (status, body) = post(
        &address,
        "/",
        "application/json",
        &pandoc_json(&big, "native"),
    );
    assert_eq!(status, 413, "{body}");
    assert_eq!(body, MEMORY_ERROR);

    let (status, body) = post(
        &address,
        "/v1/convert?from=markdown&to=native",
        "text/markdown",
        big.as_bytes(),
    );
    assert_eq!(status, 413, "{body}");
    let error: serde_json::Value = serde_json::from_str(&body).expect("a JSON error");
    assert_eq!(error["error"], MEMORY_ERROR);

    for _ in 0..8 {
        let (status, body) = post(
            &address,
            "/",
            "application/json",
            &pandoc_json("A *small* document.", "html"),
        );
        assert_eq!(status, 200, "{body}");
        assert_eq!(body, "<p>A <em>small</em> document.</p>");
    }
    assert_eq!(server.0.id(), pid);
    assert!(
        server.0.try_wait().unwrap().is_none(),
        "the server is still running"
    );
}

#[test]
fn max_memory_must_be_a_positive_number_of_mebibytes() {
    let output = Command::new(env!("CARGO_BIN_EXE_weavon"))
        .args(["server", "--max-memory", "0"])
        .env_remove("WEAVON_COMPAT")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(6));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("option `--max-memory' must be 1 or more"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

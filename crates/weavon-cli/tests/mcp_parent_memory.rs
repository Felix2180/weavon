//! The peak memory of the parent process of `weavon mcp` for one large tool
//! call. The call is larger than the memory limit, so no child converts it,
//! and the peak of the children of this program is the peak of the parent.
//!
//! Each test file is a separate program, so the peak of the children of this
//! program is the peak of the one session.
#![cfg(unix)]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed program start stops the test"
)]

use std::io::Write;
use std::process::{Command, Stdio};

use nix::sys::resource::{UsageWho, getrusage};
use serde_json::json;

const MIB: u64 = 1 << 20;
const INPUT: u64 = 64 * MIB;

fn peak_of_children() -> u64 {
    let usage = getrusage(UsageWho::RUSAGE_CHILDREN).expect("usage of the children");
    let max_rss = u64::try_from(usage.max_rss()).unwrap_or(0);
    if cfg!(target_vendor = "apple") {
        max_rss
    } else {
        max_rss * 1024
    }
}

/// The parent keeps at most three copies of a tool call: the message, the
/// decoded strings of the message and the arguments of the call. A string
/// with an escape is decoded into a copy. The test permits the memory of an
/// idle process in addition.
#[test]
fn the_parent_keeps_at_most_three_copies_of_a_tool_call() {
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "convert",
            "arguments": {
                "input": "\n".to_owned() + &"a".repeat(usize::try_from(INPUT).unwrap()),
                "to": "html",
            },
        },
    })
    .to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_weavon"))
        .args(["mcp", "--max-memory", "16"])
        .env_remove("WEAVON_COMPAT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        stdin.write_all(call.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
    });
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let reply = String::from_utf8_lossy(&output.stdout);
    assert!(
        reply.contains("The conversion needs more than 16 MiB of memory."),
        "{reply}"
    );
    let peak = peak_of_children();
    println!("peak of the parent: {} MiB", peak / MIB);
    assert!(
        peak < 3 * INPUT + 24 * MIB,
        "peak {} MiB for a call of {} MiB",
        peak / MIB,
        INPUT / MIB
    );
}

//! The peak memory of `weavon` for a standalone document of many short
//! paragraphs. The template lays out a large body in parts, so the peak
//! stays a small multiple of the peak of the HTML fragment.
//!
//! Each test file is a separate program, so the peak of the children of this
//! program is the peak of the largest conversion.
#![cfg(unix)]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed program start stops the test"
)]

use std::io::Write;
use std::process::{Command, Stdio};

use nix::sys::resource::{UsageWho, getrusage};

const PARAGRAPHS: usize = 60_000;
const WRITERS: &[&str] = &["html", "latex", "rst", "org", "typst", "man"];

fn document() -> String {
    let words = ["alpha", "bravo", "delta", "gamma", "kilo", "lima"];
    let mut text = String::new();
    for paragraph in 0..PARAGRAPHS {
        for word in 0..12 {
            text.push_str(words[(paragraph + word) % words.len()]);
            text.push(' ');
        }
        text.push_str("end.\n\n");
    }
    text
}

fn peak_of_children() -> u64 {
    let usage = getrusage(UsageWho::RUSAGE_CHILDREN).expect("usage of the children");
    let max_rss = u64::try_from(usage.max_rss()).unwrap_or(0);
    if cfg!(target_vendor = "apple") {
        max_rss
    } else {
        max_rss * 1024
    }
}

fn convert(input: &str, args: &[&str]) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_weavon"))
        .args(["-f", "markdown", "-t"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_template_lays_out_a_large_body_in_parts() {
    let input = document();
    convert(&input, &["html"]);
    let limit = peak_of_children() * 3;
    for writer in WRITERS {
        convert(&input, &[writer, "-s"]);
        let peak = peak_of_children();
        assert!(
            peak < limit,
            "{writer} -s: peak {} MiB, limit {} MiB",
            peak >> 20,
            limit >> 20
        );
    }
}

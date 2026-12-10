//! Compat mode accepts the run time system options of Pandoc, from
//! `+RTS ... -RTS` blocks and from `GHCRTS`, as the oracle does.

#![allow(
    clippy::unwrap_used,
    reason = "a failed step stops the test with a panic"
)]

use std::io::Write;
use std::process::{Command, Output, Stdio};

const HTML: &[u8] = b"<h1 id=\"hi\">Hi</h1>\n";

fn run(mode: &str, args: &[&str], ghcrts: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_weavon"));
    command
        .args(args)
        .env("WEAVON_COMPAT", mode)
        .env_remove("GHCRTS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(ghcrts) = ghcrts {
        command.env("GHCRTS", ghcrts);
    }
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"# Hi\n").unwrap();
    child.wait_with_output().unwrap()
}

fn compat(args: &[&str], ghcrts: Option<&str>) -> Output {
    run("pandoc", args, ghcrts)
}

#[test]
fn rts_blocks_are_removed_where_the_oracle_removes_them() {
    for args in [
        &["+RTS", "-K512m", "-RTS", "-t", "html"][..],
        &["-t", "html", "+RTS", "-K512m"],
        &["-t", "html", "+RTS"],
        &[
            "+RTS", "-K512m", "-RTS", "+RTS", "-A64m", "-RTS", "-t", "html",
        ],
        &["-t", "+RTS", "-K512m", "-RTS", "html"],
        &["+RTS", "-RTS", "-t", "html"],
        &["+RTS", "+RTS", "-RTS", "-t", "html"],
        &["--RTS", "-t", "html"],
        &["+RTS", "-K512m", "--RTS", "-t", "html"],
        &["-RTS", "-t", "html"],
        &["+RTS", "-M3g", "-N2", "-Z", "-RTS", "-t", "html"],
    ] {
        let output = compat(args, None);
        assert_eq!(output.status.code(), Some(0), "{args:?} {output:?}");
        assert_eq!(output.stdout, HTML, "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?} {output:?}");
    }
}

#[test]
fn ghcrts_options_are_read_as_the_oracle_reads_them() {
    for ghcrts in ["-K512m", "-M3g -A64m", ""] {
        let output = compat(&["-t", "html"], Some(ghcrts));
        assert_eq!(output.status.code(), Some(0), "{ghcrts:?} {output:?}");
        assert_eq!(output.stdout, HTML, "{ghcrts:?}");
    }
}

#[test]
fn bad_rts_options_give_the_errors_of_the_oracle() {
    for (args, ghcrts, error) in [
        (
            &["+RTS", "-K512m", "-t", "html"][..],
            None,
            "weavon: unexpected RTS argument: html\n",
        ),
        (
            &["+RTS", "foo", "-RTS", "-t", "html"],
            None,
            "weavon: unexpected RTS argument: foo\n",
        ),
        (
            &["+RTS", "-Rfoo", "-RTS", "-t", "html"],
            None,
            "weavon: the flag -Rfoo requires the program to be built with -prof\n",
        ),
        (
            &["-t", "html"],
            Some("foo -K1m"),
            "weavon: unexpected RTS argument: foo\n",
        ),
        (
            &["-t", "html"],
            Some("--RTS"),
            "weavon: unknown RTS option: --RTS\n",
        ),
        (
            &["-t", "html"],
            Some("+RTS -K1m -RTS"),
            "weavon: unexpected RTS argument: +RTS\nweavon: the flag -RTS requires the program to be built with -prof\n",
        ),
        (
            &["--version"],
            Some("foo"),
            "weavon: unexpected RTS argument: foo\n",
        ),
    ] {
        let output = compat(args, ghcrts);
        assert_eq!(output.status.code(), Some(1), "{args:?} {ghcrts:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), error);
        assert!(output.stdout.is_empty(), "{args:?} {ghcrts:?}");
    }
}

#[test]
fn rts_options_end_at_the_end_of_the_options() {
    let output = compat(&["-t", "html", "--", "+RTS", "-K1m", "-RTS"], None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "[WARNING] Could not deduce format from file extension  or  or \n  Defaulting to markdown\n+RTS: withBinaryFile: does not exist (No such file or directory)\n"
    );
}

#[test]
fn the_rts_options_apply_before_the_version() {
    let output = compat(&["+RTS", "-K512m", "-RTS", "--version"], None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.starts_with(b"weavon "), "{output:?}");
}

#[test]
fn native_mode_reads_no_rts_options() {
    let output = run("native", &["+RTS", "-K512m", "-RTS", "-t", "html"], None);
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    let output = run("native", &["-t", "html"], Some("foo"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, HTML);
}

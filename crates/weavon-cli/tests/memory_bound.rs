//! The memory limit of one conversion, with the watcher, the ceiling of the
//! allocator and the child process.

#![allow(
    clippy::unwrap_used,
    reason = "a failed step stops the test with a panic"
)]

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use weavon::memory::{MEMORY_EXIT_CODE, MemoryLimit};
use weavon_cli::memory::{OnStop, Watcher};

const MIB: u64 = 1 << 20;
const PROBE: &str = "WEAVON_MEMORY_PROBE";

fn run_probe(mode: &str) -> std::process::Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "probe", "--nocapture", "--test-threads=1"])
        .env(PROBE, mode)
        .output()
        .unwrap()
}

/// The work of a probe process. The test binary uses the allocator of
/// `weavon-cli`, so a probe has the allocator of the `weavon` program and one
/// allocating thread, as a child.
#[test]
fn probe() {
    let Ok(mode) = std::env::var(PROBE) else {
        return;
    };
    // A Vec doubles its capacity. With a limit that is not a power of two,
    // the doubling that passes the limit stays below the ceiling. The
    // watcher must run before the Vec fills and doubles again, so a large
    // limit gives it more time on a busy machine.
    let limit = MemoryLimit::from_bytes(96 * MIB);
    match mode.as_str() {
        "grow" => {
            let watcher = Watcher::start(
                limit,
                OnStop::Report(b"stopped by the watcher\n".to_vec().into()),
            )
            .unwrap();
            watcher.arm();
            let mut bytes = Vec::new();
            loop {
                bytes.extend_from_slice(&[1_u8; 4096]);
                std::hint::black_box(&bytes);
            }
        }
        "burst" => {
            let watcher = Watcher::start(limit, OnStop::Exit).unwrap();
            watcher.arm();
            let bytes = Vec::<u8>::with_capacity(512 << 20);
            std::hint::black_box(&bytes);
        }
        "race" => {
            let watcher = Watcher::start(limit, OnStop::Exit).unwrap();
            watcher.arm();
            // Each request is above the ceiling, so the allocator refuses
            // each one. Two threads ask at the same time.
            let refused = || {
                let mut bytes = Vec::<u8>::new();
                bytes.try_reserve_exact(1 << 30).is_ok()
            };
            std::thread::spawn(move || {
                loop {
                    std::hint::black_box(refused());
                }
            });
            let mut kept = Vec::new();
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(5) {
                let mut bytes = Vec::<u8>::new();
                if bytes.try_reserve_exact(3 * limit.bytes() as usize).is_ok() && kept.len() < 4 {
                    kept.push(bytes);
                }
            }
            eprintln!("passed the ceiling {} times", kept.len());
            std::process::exit(0);
        }
        _ => unreachable!("unknown probe {mode}"),
    }
}

#[test]
fn a_growing_vec_gives_the_exit_of_the_watcher_and_not_an_abort() {
    for _ in 0..6 {
        let output = run_probe("grow");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(MEMORY_EXIT_CODE), "{stderr}");
        assert!(stderr.contains("stopped by the watcher"), "{stderr}");
    }
}

/// While the allocator refuses an allocation on one thread, its count of
/// the free bytes passes zero for a moment, and an allocation on a second
/// thread can pass the ceiling.
#[test]
fn an_allocation_that_passes_the_ceiling_during_a_refusal_stops_the_process() {
    let output = run_probe("race");
    let stderr = String::from_utf8_lossy(&output.stderr);
    // A machine that runs one thread at a time can give no race.
    let no_race = output.status.success() && stderr.contains("passed the ceiling 0 times");
    assert!(
        no_race || output.status.code() == Some(MEMORY_EXIT_CODE),
        "{:?} {stderr}",
        output.status
    );
}

#[test]
fn an_allocation_above_the_ceiling_stops_the_process() {
    let output = run_probe("burst");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("memory allocation of 536870912 bytes failed"),
        "{stderr}"
    );
}

fn frame(out: &mut Vec<u8>, payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(payload);
}

fn field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn mcp_settings() -> Vec<u8> {
    let mut settings = Vec::new();
    settings.extend_from_slice(&0_u64.to_le_bytes());
    field(&mut settings, b"");
    settings.extend_from_slice(&0_u64.to_le_bytes());
    settings.extend_from_slice(&0_u64.to_le_bytes());
    settings.extend_from_slice(&60_000_u64.to_le_bytes());
    settings.extend_from_slice(&(64 * MIB).to_le_bytes());
    let mut out = Vec::new();
    frame(&mut out, &settings);
    out
}

fn convert_job(markdown: &str, to: &str) -> Vec<u8> {
    let params = serde_json::json!({
        "name": "convert",
        "arguments": {"input": markdown, "from": "markdown", "to": to},
    });
    // The job number, then the time left in milliseconds.
    let mut job = 1_u64.to_le_bytes().to_vec();
    job.extend_from_slice(&60_000_u64.to_le_bytes());
    field(&mut job, params.to_string().as_bytes());
    let mut out = Vec::new();
    frame(&mut out, &job);
    out
}

fn markdown(paragraphs: usize) -> String {
    "Some *emphasis*, a [link](https://example.com) and `code` in a paragraph.\n\n"
        .repeat(paragraphs)
}

/// Starts a worker of `weavon mcp` with `limit` and returns it with its
/// channel.
fn child(limit: u64) -> (std::process::Child, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let child = Command::new(env!("CARGO_BIN_EXE_weavon"))
        .args(["__weavon-worker", "mcp", &limit.to_string()])
        .env("WEAVON_WORKER_CHANNEL", format!("{port} key"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut channel, _) = listener.accept().unwrap();
    let mut key = [0_u8; 3];
    channel.read_exact(&mut key).unwrap();
    assert_eq!(&key, b"key");
    (child, channel)
}

fn thread_count(pid: u32) -> Option<usize> {
    if cfg!(target_os = "linux") {
        return std::fs::read_dir(format!("/proc/{pid}/task"))
            .ok()
            .map(Iterator::count);
    }
    let output = if cfg!(target_os = "macos") {
        Command::new("ps")
            .args(["-M", "-p", &pid.to_string()])
            .output()
    } else if cfg!(windows) {
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).Threads.Count"),
            ])
            .output()
    } else {
        return None;
    };
    let text = String::from_utf8(output.ok()?.stdout).ok()?;
    if cfg!(windows) {
        text.trim().parse().ok()
    } else {
        // `ps -M` writes a header line and one line for each thread.
        Some(text.lines().count().saturating_sub(1)).filter(|count| *count > 0)
    }
}

/// The race of the counting allocator needs two threads that allocate at
/// the same time. A child has three threads. The main thread waits for the
/// conversion thread, and the watcher does not allocate. No thread starts
/// during a conversion.
#[test]
fn a_child_converts_with_one_allocating_thread() {
    let (mut child, mut channel) = child(2048 * MIB);
    let pid = child.id();
    channel.write_all(&mcp_settings()).unwrap();
    // The child is ready when its watcher runs, with three threads on Unix. The
    // test waits a fixed time where it does not know the threads of the
    // system loader (Windows).
    let started = Instant::now();
    let mut idle = thread_count(pid);
    while cfg!(unix)
        && idle.is_some_and(|count| count < 3)
        && started.elapsed() < Duration::from_secs(30)
    {
        std::thread::sleep(Duration::from_millis(20));
        idle = thread_count(pid);
    }
    if cfg!(windows) {
        std::thread::sleep(Duration::from_secs(2));
        idle = thread_count(pid);
    }
    let idle = idle.expect("the test reads the threads of a process");
    let mut replies = channel.try_clone().unwrap();
    let reader = std::thread::spawn(move || {
        let mut reply = Vec::new();
        replies.read_to_end(&mut reply).unwrap();
        reply
    });
    channel
        .write_all(&convert_job(&markdown(40_000), "docx"))
        .unwrap();
    channel.shutdown(Shutdown::Write).unwrap();
    let started = Instant::now();
    let mut busiest = idle;
    let mut samples = 0;
    while !reader.is_finished() && started.elapsed() < Duration::from_secs(120) {
        if let Some(count) = thread_count(pid) {
            busiest = busiest.max(count);
            samples += 1;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let reply = reader.join().unwrap();
    let status = child.wait().unwrap();
    assert!(status.success(), "{status:?}");
    assert!(reply.len() > 16, "no reply");
    assert!(samples > 0, "the conversion ended before a sample");
    assert_eq!(busiest, idle, "a thread started during the conversion");
    if cfg!(unix) {
        assert_eq!(idle, 3);
    }
}

#[test]
fn a_child_over_its_limit_ends_with_the_memory_exit_code() {
    let (child, mut channel) = child(32 * MIB);
    channel.write_all(&mcp_settings()).unwrap();
    channel
        .write_all(&convert_job(&markdown(40_000), "native"))
        .unwrap();
    channel.shutdown(Shutdown::Write).unwrap();
    let mut reply = Vec::new();
    channel.read_to_end(&mut reply).unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(MEMORY_EXIT_CODE),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(reply.is_empty());
}

fn cli(name: &str, args: &[&str]) -> (std::process::Output, std::path::PathBuf) {
    cli_with(name, args, None)
}

fn cli_with(
    name: &str,
    args: &[&str],
    ghcrts: Option<&str>,
) -> (std::process::Output, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("weavon-memory-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("big.md"), markdown(40_000)).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_weavon"));
    command
        .args(args)
        .current_dir(&dir)
        .env_remove("WEAVON_COMPAT")
        .env_remove("GHCRTS");
    if let Some(ghcrts) = ghcrts {
        command.env("GHCRTS", ghcrts);
    }
    (command.output().unwrap(), dir)
}

#[test]
fn a_command_line_conversion_over_max_memory_stops_with_no_output_file() {
    let (output, dir) = cli(
        "file",
        &[
            "--max-memory",
            "32",
            "big.md",
            "-t",
            "native",
            "-o",
            "big.native",
        ],
    );
    assert_eq!(output.status.code(), Some(MEMORY_EXIT_CODE));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "The conversion needs more than 32 MiB of memory. Raise the limit with --max-memory.\n"
    );
    assert!(!dir.join("big.native").exists(), "a partial output file");
    let _ = std::fs::remove_dir_all(dir);

    let (output, dir) = cli("stdout", &["--max-memory=32", "big.md", "-t", "native"]);
    assert_eq!(output.status.code(), Some(MEMORY_EXIT_CODE));
    assert!(output.stdout.is_empty());
    let _ = std::fs::remove_dir_all(dir);

    let (output, dir) = cli("none", &["big.md", "-t", "native", "-o", "big.native"]);
    assert!(output.status.success(), "{output:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn max_memory_must_be_a_positive_number_of_mebibytes() {
    for value in ["0", "lots"] {
        let (output, dir) = cli("option", &["--max-memory", value, "big.md"]);
        assert_eq!(output.status.code(), Some(6), "{value}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(&format!(
                "--max-memory must be a whole number of MiB from 1, not '{value}'"
            )),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn max_memory_does_not_work_with_output_dir() {
    let (output, dir) = cli(
        "batch",
        &["--max-memory=32", "--output-dir", "out", "big.md"],
    );
    assert_eq!(output.status.code(), Some(6));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "weavon: --max-memory needs one output file, not --output-dir.\n"
    );
    assert!(!dir.join("out").exists());
    let _ = std::fs::remove_dir_all(dir);
}

const HEAP_MESSAGE: &str = "weavon: Heap exhausted;\nweavon: Current maximum heap size is 33554432 bytes (32 MB).\nweavon: Use `+RTS -M<size>' to increase it.\n";

#[test]
fn a_compat_heap_limit_stops_the_conversion_as_pandoc_does() {
    let args = [
        "--compat=pandoc",
        "+RTS",
        "-M32m",
        "-RTS",
        "big.md",
        "-t",
        "native",
        "-o",
        "big.native",
    ];
    let (output, dir) = cli("rts", &args);
    assert_eq!(output.status.code(), Some(MEMORY_EXIT_CODE));
    assert_eq!(String::from_utf8_lossy(&output.stderr), HEAP_MESSAGE);
    assert!(!dir.join("big.native").exists(), "a partial output file");
    let _ = std::fs::remove_dir_all(dir);

    let (output, dir) = cli_with(
        "ghcrts",
        &["--compat=pandoc", "big.md", "-t", "native"],
        Some("-N2 -M32m"),
    );
    assert_eq!(output.status.code(), Some(MEMORY_EXIT_CODE));
    assert_eq!(String::from_utf8_lossy(&output.stderr), HEAP_MESSAGE);
    assert!(output.stdout.is_empty());
    let _ = std::fs::remove_dir_all(dir);

    let (output, dir) = cli_with(
        "rts-off",
        &[
            "--compat=pandoc",
            "+RTS",
            "-N2",
            "-RTS",
            "big.md",
            "-t",
            "native",
            "-o",
            "big.native",
        ],
        Some("-Z"),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(dir.join("big.native").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn native_mode_does_not_read_rts_options() {
    let (output, dir) = cli_with(
        "native-rts",
        &["big.md", "-t", "native", "-o", "big.native"],
        Some("-M32m"),
    );
    assert!(output.status.success(), "{output:?}");
    let _ = std::fs::remove_dir_all(dir);
    let (output, dir) = cli("native-plus-rts", &["+RTS", "-M32m", "-RTS", "big.md"]);
    assert!(!output.status.success());
    assert_ne!(output.status.code(), Some(MEMORY_EXIT_CODE));
    let _ = std::fs::remove_dir_all(dir);
}

//! A filter that the start guard refuses never starts: not directly, not
//! through the interpreter of its file extension and not through the shell.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use super::Work;

/// The interpreters that a filter file that is not executable starts in.
const INTERPRETERS: [(&str, &str); 7] = [
    ("py", "python"),
    ("hs", "runhaskell"),
    ("pl", "perl"),
    ("rb", "ruby"),
    ("php", "php"),
    ("js", "node"),
    ("r", "Rscript"),
];

#[derive(Clone, Copy, Debug)]
enum Change {
    /// Each account can write the filter.
    Mode,
    /// An entry of the access control list lets each account write the filter.
    #[cfg(target_os = "macos")]
    AccessList,
    /// A filter that runs first writes other bytes into the filter.
    Content,
}

const CHANGES: &[Change] = &[
    Change::Mode,
    #[cfg(target_os = "macos")]
    Change::AccessList,
    Change::Content,
];

fn write_mode(work: &Work, name: &str, text: &str, mode: u32) {
    work.write(name, text);
    std::fs::set_permissions(work.path(name), std::fs::Permissions::from_mode(mode))
        .expect("the mode is set");
}

/// Makes a project with the filter `filter` and an interpreter for each
/// file extension in a folder outside the project. Each program marks its
/// start with a file in the work folder.
fn project(work: &Work, filter: &str, mode: u32, change: Change) {
    for (_, interpreter) in INTERPRETERS {
        write_mode(
            work,
            &format!("tools/{interpreter}"),
            &format!(
                "#!/bin/sh\n: > '{}'\ncat\n",
                work.path("INTERPRETER-RAN").display()
            ),
            0o755,
        );
    }
    // A file with no `#!` line starts in the shell.
    let first_line = if filter.contains('.') {
        "#!/bin/sh\n"
    } else {
        ""
    };
    let script = format!(
        "{first_line}: > '{}'\ncat\n",
        work.path("SCRIPT-RAN").display()
    );
    write_mode(work, &format!("p/{filter}"), &script, mode);
    work.write("p/doc.md", "word\n");
    let config = match change {
        Change::Content => {
            work.write("p/changed", &script.replace("SCRIPT-RAN", "CHANGED-RAN"));
            write_mode(
                work,
                "p/first.sh",
                &format!("#!/bin/sh\ncat changed > {filter}\ncat\n"),
                0o755,
            );
            format!("filters: [./first.sh, ./{filter}]\nto: plain\n")
        }
        _ => format!("filters: [./{filter}]\nto: plain\n"),
    };
    work.write("p/weavon.yaml", &config);
}

fn apply(work: &Work, filter: &str, change: Change) {
    let path = work.path(&format!("p/{filter}"));
    match change {
        Change::Mode => {
            let mode = std::fs::metadata(&path)
                .expect("the filter exists")
                .permissions()
                .mode();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode | 0o666))
                .expect("the mode is set");
        }
        #[cfg(target_os = "macos")]
        Change::AccessList => {
            let status = std::process::Command::new("/bin/chmod")
                .args(["+a", "everyone allow write"])
                .arg(&path)
                .status()
                .expect("chmod runs");
            assert!(status.success());
        }
        Change::Content => {}
    }
}

fn path(work: &Work) -> String {
    format!(
        "{}:{}",
        work.path("tools").display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

/// Trusts the project, changes the filter, converts, and checks that no
/// program of the filter started.
fn refused(name: &str, filter: &str, mode: u32) {
    for &change in CHANGES {
        let work = Work::new(&format!("refused-{name}-{change:?}"));
        project(&work, filter, mode, change);
        let trust = work.run_with_path("p", &["trust"], &path(&work));
        assert_eq!(trust.code, 0, "{filter} {change:?}: {}", trust.stderr);
        apply(&work, filter, change);
        let run = work.run_with_path("p", &["doc.md"], &path(&work));
        for mark in ["SCRIPT-RAN", "INTERPRETER-RAN", "CHANGED-RAN"] {
            assert!(
                !work.path(mark).exists(),
                "{filter} {change:?}: {mark}\n{}",
                run.stderr
            );
        }
        assert_ne!(run.code, 0, "{filter} {change:?}: {}", run.stderr);
        assert!(
            run.stderr.contains("changed after 'weavon trust'") || run.stderr.contains("writable"),
            "{filter} {change:?}: {}",
            run.stderr
        );
    }
}

#[test]
fn a_refused_executable_filter_starts_in_no_interpreter() {
    for (extension, _) in INTERPRETERS {
        refused(extension, &format!("filt.{extension}"), 0o755);
    }
    refused("no-line", "filt", 0o755);
}

#[test]
fn a_refused_filter_that_is_not_executable_starts_in_no_interpreter() {
    for (extension, _) in INTERPRETERS {
        refused(
            &format!("{extension}-read"),
            &format!("filt.{extension}"),
            0o644,
        );
    }
}

#[test]
fn a_refused_webassembly_filter_is_not_loaded() {
    let work = Work::new("refused-wasm");
    write_mode(&work, "p/filt.wasm", "\0asm\u{1}\0\0\0", 0o644);
    work.write("p/doc.md", "word\n");
    work.write("p/weavon.yaml", "filters: [./filt.wasm]\nto: plain\n");
    let trust = work.run("p", &["trust"]);
    assert_eq!(trust.code, 0, "{}", trust.stderr);
    apply(&work, "filt.wasm", Change::Mode);
    let run = work.run("p", &["doc.md"]);
    assert_ne!(run.code, 0, "{}", run.stderr);
    assert!(run.stderr.contains("writable"), "{}", run.stderr);
    assert!(!run.stderr.contains("WebAssembly"), "{}", run.stderr);
}

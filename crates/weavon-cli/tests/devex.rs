//! End-to-end tests of `weavon completions`, the `pandoc` check of
//! `weavon doctor` and the native `--help`.

#![allow(
    clippy::expect_used,
    reason = "a failed program start or file write stops the test"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

/// A private work folder. `Drop` removes it.
struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Work {
        let dir = std::env::temp_dir().join(format!("weavon-devex-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).expect("the old work folder is removed");
        }
        std::fs::create_dir_all(dir.join(".git")).expect("the work folder is made");
        Work(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(work: &Work, args: &[&str], setup: impl FnOnce(&mut Command)) -> Run {
    let mut command = Command::new(WEAVON);
    command
        .args(args)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", work.path(".home"));
    setup(&mut command);
    let output = command.output().expect("weavon runs");
    Run {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn completions(work: &Work, shell: &str) -> String {
    let result = run(work, &["completions", shell], |_| {});
    assert_eq!(result.code, 0, "{shell}: {}", result.stderr);
    result.stdout
}

#[test]
fn completions_prints_a_script_for_each_shell() {
    let work = Work::new("shells");
    let markers = [
        ("bash", "complete -o default -F _weavon weavon"),
        ("zsh", "#compdef weavon"),
        (
            "fish",
            "complete -c weavon -s f -s r -l from -l read -x -a '",
        ),
        (
            "powershell",
            "Register-ArgumentCompleter -Native -CommandName 'weavon'",
        ),
    ];
    for (shell, marker) in markers {
        let script = completions(&work, shell);
        assert!(script.contains(marker), "{shell}: {script}");
        for word in [
            "build",
            "watch",
            "chunk",
            "inspect",
            "doctor",
            "completions",
            "server",
            "--pdf-engine",
            "--citeproc",
            "--lua-filter",
            "--compat",
            "--math-svg",
            "--main-content",
            "--sandbox",
            "gfm",
            "llm-markdown",
            "embedded",
        ] {
            let word = match word.strip_prefix("--") {
                Some(long) if shell == "fish" => format!("-l {long}"),
                _ => word.to_owned(),
            };
            assert!(script.contains(&word), "{shell}: {word}");
        }
    }
}

#[cfg(unix)]
fn bash_complete(script: &Path, words: &[&str]) -> Vec<String> {
    let output = Command::new("bash")
        .arg("-c")
        .arg(
            "source \"$1\"; shift; COMP_WORDS=(\"$@\"); COMP_CWORD=$(( $# - 1 )); \
             _weavon; printf '%s\\n' \"${COMPREPLY[@]}\"",
        )
        .arg("bash")
        .arg(script)
        .args(words)
        .output()
        .expect("bash runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(unix)]
#[test]
fn the_bash_script_completes_commands_options_and_values() {
    let work = Work::new("bash");
    let script = work.path("weavon.bash");
    std::fs::write(&script, completions(&work, "bash")).expect("the script is written");
    let cases: [(&[&str], &[&str]); 7] = [
        (&["weavon", "bu"], &["build"]),
        (&["weavon", "-t", "html"], &["html", "html4", "html5"]),
        (
            &["weavon", "--from", "=", "commonmark"],
            &["commonmark", "commonmark_x"],
        ),
        (&["weavon", "--pdf-engine", "emb"], &["embedded"]),
        (&["weavon", "--compat", "=", "pan"], &["pandoc-3.13"]),
        (&["weavon", "completions", "p"], &["powershell"]),
        (&["weavon", "--math-s"], &["--math-svg"]),
    ];
    for (words, expected) in cases {
        assert_eq!(bash_complete(&script, words), expected, "{words:?}");
    }
    assert!(bash_complete(&script, &["weavon", "-o", ""]).is_empty());
}

#[test]
fn completions_rejects_a_bad_shell_and_a_missing_shell() {
    let work = Work::new("bad-shell");
    let bad = run(&work, &["completions", "tcsh"], |_| {});
    assert_eq!(bad.code, 6);
    assert!(bad.stdout.is_empty());
    assert_eq!(
        bad.stderr,
        "weavon completions: unknown shell 'tcsh'. Use bash, zsh, fish or powershell.\n\
         Try weavon completions --help for more information.\n"
    );
    let missing = run(&work, &["completions"], |_| {});
    assert_eq!(missing.code, 6);
    assert!(
        missing.stderr.contains("a SHELL is necessary"),
        "{}",
        missing.stderr
    );
    let help = run(&work, &["completions", "--help"], |_| {});
    assert_eq!(help.code, 0);
    assert!(
        help.stdout
            .contains("weavon completions zsh > \"${fpath[1]}/_weavon\"")
    );
}

#[test]
fn compat_mode_reads_completions_as_an_input_file() {
    let work = Work::new("compat");
    let mut runs = vec![
        run(
            &work,
            &["--compat=pandoc-3.13", "completions", "bash"],
            |_| {},
        ),
        run(&work, &["completions", "bash"], |command| {
            command.env("WEAVON_COMPAT", "pandoc-3.13");
        }),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        runs.push(run(&work, &["completions", "bash"], |command| {
            command.arg0("pandoc");
        }));
    }
    for result in runs {
        assert_eq!(result.code, 1, "{}", result.stderr);
        assert!(result.stdout.is_empty());
        assert!(
            result.stderr.ends_with(
                "completions: withBinaryFile: does not exist (No such file or directory)\n"
            ),
            "{}",
            result.stderr
        );
    }
}

fn doctor_json(work: &Work, path: &Path) -> serde_json::Value {
    let result = run(work, &["doctor", "--json"], |command| {
        command.env("PATH", path);
    });
    assert_eq!(result.code, 0, "{}", result.stderr);
    serde_json::from_str(&result.stdout).expect("doctor prints JSON")
}

#[test]
fn doctor_reports_the_pandoc_on_the_path() {
    let work = Work::new("doctor");
    let empty = work.path("empty");
    std::fs::create_dir_all(&empty).expect("the folder is made");
    let report = doctor_json(&work, &empty);
    for key in [
        "version",
        "mode",
        "lua",
        "lpeg",
        "server",
        "highlight_syntaxes",
        "user_data_dir",
        "user_data_dir_exists",
        "csl_locales",
        "config",
        "pdf_engines",
    ] {
        assert!(report.get(key).is_some(), "{key}");
    }
    assert_eq!(report["pandoc_on_path"], serde_json::Value::Null);
    assert_eq!(report["pandoc_is_weavon"], false);
    let text = run(&work, &["doctor"], |command| {
        command.env("PATH", &empty);
    });
    assert!(
        text.stdout.contains("pandoc on path: not found\n  hint: "),
        "{}",
        text.stdout
    );

    let linked = work.path("linked");
    std::fs::create_dir_all(&linked).expect("the folder is made");
    #[cfg(unix)]
    let pandoc = {
        let pandoc = linked.join("pandoc");
        std::os::unix::fs::symlink(WEAVON, &pandoc).expect("the link is made");
        pandoc
    };
    #[cfg(windows)]
    let pandoc = {
        let pandoc = linked.join("pandoc.exe");
        std::fs::copy(WEAVON, &pandoc).expect("the copy is made");
        linked.join("pandoc")
    };
    let report = doctor_json(&work, &linked);
    assert_eq!(report["pandoc_is_weavon"], true);
    assert_eq!(report["pandoc_on_path"], pandoc.display().to_string());
    let text = run(&work, &["doctor"], |command| {
        command.env("PATH", &linked);
    });
    assert!(
        text.stdout.contains("(weavon, drop-in mode is on)"),
        "{}",
        text.stdout
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let other = work.path("other");
        std::fs::create_dir_all(&other).expect("the folder is made");
        let fake = other.join("pandoc");
        std::fs::write(&fake, "#!/bin/sh\necho pandoc 3.13\n").expect("the file is written");
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755))
            .expect("the mode is set");
        let report = doctor_json(&work, &other);
        assert_eq!(report["pandoc_is_weavon"], false);
        assert_eq!(report["pandoc_on_path"], fake.display().to_string());
    }
}

#[test]
fn native_help_leads_with_the_quick_start_and_compat_help_is_unchanged() {
    let work = Work::new("help");
    let native = run(&work, &["--help"], |_| {});
    assert_eq!(native.code, 0);
    assert!(
        native.stdout.starts_with("Weavon converts documents"),
        "{}",
        native.stdout
    );
    let quick = native.stdout.find("Quick start:").expect("a quick start");
    let commands = native.stdout.find("Commands:").expect("a command list");
    let options = native
        .stdout
        .find("Pandoc options:")
        .expect("the Pandoc options");
    assert!(quick < commands && commands < options);
    for line in [
        "  weavon notes.md -o notes.html\n",
        "  weavon notes.md -o notes.pdf --pdf-engine=embedded\n",
        "  ln -s \"$(command -v weavon)\" ~/.local/bin/pandoc\n",
        "  completions  Print a shell completion script\n",
        "  server       Run the HTTP conversion server\n",
    ] {
        assert!(native.stdout.contains(line), "{line}");
    }
    let compat = run(&work, &["--compat=pandoc-3.13", "--help"], |_| {});
    assert_eq!(compat.code, 0);
    assert!(compat.stdout.starts_with("pandoc [OPTIONS] [FILES]\n"));
    assert!(!compat.stdout.contains("Quick start"));
    assert!(!compat.stdout.contains("completions"));
    let (_, pandoc_options) = compat.stdout.split_once('\n').expect("a usage line");
    assert!(native.stdout.ends_with(pandoc_options));
}

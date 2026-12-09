//! End-to-end tests of native mode and of the compat-mode guarantees
//! (ADR 28 and ADR 34).

#![allow(
    clippy::expect_used,
    reason = "a failed program start or file write stops the test"
)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

/// A private work folder with a `.git` folder, so that the search for
/// `weavon.yaml` stops in it. `Drop` removes it.
struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Work {
        let dir = std::env::temp_dir().join(format!(
            "weavon-native-wishlist-{name}-{}",
            std::process::id()
        ));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).expect("the old work folder is removed");
        }
        std::fs::create_dir_all(dir.join(".git")).expect("the work folder is made");
        Work(dir)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the folder is made");
        }
        std::fs::write(path, text).expect("the file is written");
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).expect("the file is read")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn run(&self, args: &[&str], stdin: &str) -> Run {
        self.run_with(args, stdin, |_| {})
    }

    fn run_with(&self, args: &[&str], stdin: &str, setup: impl FnOnce(&mut Command)) -> Run {
        let mut command = Command::new(WEAVON);
        command
            .args(args)
            .current_dir(&self.0)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", self.0.join(".home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        setup(&mut command);
        let mut child = command.spawn().expect("weavon starts");
        let mut pipe = child.stdin.take().expect("stdin");
        let input = stdin.as_bytes().to_vec();
        let writer = std::thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(&input);
        });
        let output = child.wait_with_output().expect("weavon ends");
        writer.join().expect("the input is written");
        Run {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            stderr: String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

const PANDOC_UNKNOWN_CLEAN: &str =
    "Unknown option --clean.\nTry pandoc --help for more information.\n";

/// The three ways to select compat mode.
fn compat_runs(work: &Work, args: &[&str], stdin: &str) -> Vec<Run> {
    let mut flagged = vec!["--compat=pandoc-3.14"];
    flagged.extend_from_slice(args);
    #[cfg_attr(not(unix), expect(unused_mut))]
    let mut runs = vec![
        work.run(&flagged, stdin),
        work.run_with(args, stdin, |command| {
            command.env("WEAVON_COMPAT", "pandoc-3.14");
        }),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        runs.push(work.run_with(args, stdin, |command| {
            command.arg0("pandoc");
        }));
    }
    runs
}

#[test]
fn compat_mode_rejects_native_options_with_the_pandoc_message() {
    let work = Work::new("compat-options");
    for run in compat_runs(&work, &["--clean"], "") {
        assert_eq!((run.code, run.stderr.as_str()), (6, PANDOC_UNKNOWN_CLEAN));
    }
    for option in [
        "--main-content",
        "--base-url=x",
        "--diagnostics=json",
        "--profile=x",
        "--print-config",
        "--no-config",
        "--output-dir=x",
        "--jobs=2",
        "--keep-going",
        "--emit-llms-txt",
        "--math-svg",
    ] {
        for run in compat_runs(&work, &[option], "") {
            let name = option.split('=').next().unwrap_or(option);
            assert_eq!(run.code, 6, "{option}");
            assert_eq!(
                run.stderr,
                format!("Unknown option {name}.\nTry pandoc --help for more information.\n")
            );
        }
    }
    for run in compat_runs(&work, &["--tabel-of-contents"], "") {
        assert_eq!(
            run.stderr,
            "Unknown option --tabel-of-contents.\nTry pandoc --help for more information.\n"
        );
        assert!(!run.stderr.contains("Did you mean"));
    }
}

#[test]
fn compat_mode_rejects_native_formats_and_extensions() {
    let work = Work::new("compat-formats");
    for run in compat_runs(&work, &["-f", "markdown+x_include"], "x") {
        assert_eq!(run.code, 23);
        assert_eq!(
            run.stderr,
            "The extension 'x_include' is not supported for markdown.\n\
             Use --list-extensions=markdown to list supported extensions.\n"
        );
    }
    for run in compat_runs(&work, &["-f", "obsidian"], "x") {
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (21, "Unknown input format 'obsidian'\n")
        );
    }
    for run in compat_runs(&work, &["-t", "docux"], "x") {
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (22, "Unknown output format 'docux'\n")
        );
    }
}

#[test]
fn compat_mode_treats_subcommand_words_as_files_and_stdin_as_markdown() {
    let work = Work::new("compat-files");
    for run in compat_runs(&work, &["lint"], "") {
        assert_eq!(run.code, 1);
        assert!(
            run.stderr
                .ends_with("lint: withBinaryFile: does not exist (No such file or directory)\n"),
            "{}",
            run.stderr
        );
    }
    for run in compat_runs(&work, &["-t", "native"], "<p>hi</p>\n") {
        assert_eq!(run.code, 0);
        assert!(
            run.stdout.contains("RawBlock (Format \"html\") \"<p>\""),
            "{}",
            run.stdout
        );
    }
}

#[test]
fn native_mode_gives_did_you_mean_hints() {
    let work = Work::new("hints");
    let run = work.run(&["--tabel-of-contents"], "");
    assert_eq!(run.code, 6);
    assert_eq!(
        run.stderr,
        "Unknown option --tabel-of-contents.\nDid you mean '--table-of-contents'?\nTry weavon --help-all or weavon help convert for more information.\n"
    );
    let run = work.run(&["--embed-resourcez"], "");
    assert!(run.stderr.contains("Did you mean '--embed-resources'?"));
    let run = work.run(&["-t", "docux"], "x");
    assert_eq!(
        (run.code, run.stderr.as_str()),
        (
            22,
            "Unknown output format 'docux'\nDid you mean 'docx'? Run 'weavon --list-output-formats' to see supported formats.\n"
        )
    );
    let run = work.run(&["-f", "bogus"], "x");
    assert_eq!(
        (run.code, run.stderr.as_str()),
        (
            21,
            "Unknown input format 'bogus'\nRun 'weavon --list-input-formats' to see supported formats.\n"
        )
    );
    let run = work.run(&["-t", "bogus"], "x");
    assert_eq!(
        (run.code, run.stderr.as_str()),
        (
            22,
            "Unknown output format 'bogus'\nRun 'weavon --list-output-formats' to see supported formats.\n"
        )
    );
    let run = work.run(&["-f", "markdown+fenced-divs"], "x");
    assert_eq!(run.code, 23);
    assert!(
        run.stderr.ends_with("Did you mean 'fenced_divs'?\n"),
        "{}",
        run.stderr
    );
    let run = work.run(&["lint", "--fail-onn=never"], "");
    assert!(
        run.stderr.contains("Did you mean '--fail-on'?"),
        "{}",
        run.stderr
    );
}

#[test]
fn the_command_line_wins_over_the_variable_and_the_program_name() {
    let work = Work::new("mode-order");
    let run = work.run_with(
        &["--compat=native", "-t", "plain"],
        "<p>hi <b>x</b></p>",
        |c| {
            c.env("WEAVON_COMPAT", "pandoc-3.14");
        },
    );
    assert_eq!(run.stdout, "hi x\n");
    let run = work.run(&["--compat=pandoc-3.12"], "");
    assert_eq!(run.code, 6);
}

#[test]
fn native_mode_sniffs_html_on_standard_input() {
    let work = Work::new("sniff");
    let run = work.run(
        &["-t", "plain"],
        "<html><body><p>Hello <b>world</b></p></body></html>\n",
    );
    assert_eq!((run.code, run.stdout.as_str()), (0, "Hello world\n"));
}

#[test]
fn main_content_and_clean_give_llm_markdown() {
    let work = Work::new("llm");
    work.write(
        "page.html",
        "<html><head><title>T</title><script>var tracking = 1;</script></head><body>\n\
         <nav><a href=\"/\">Home</a> <a href=\"/about\">About</a></nav>\n\
         <main><article><h1>Real Title</h1>\n\
         <p class=\"lead\">This is the main article text with <a href=\"/doc/x\">a link</a> and many words so the text density wins.</p>\n\
         <p>Second paragraph of the main article, long enough to count as dense text.</p></article></main>\n\
         <footer>Copyright 2026 Footer text</footer></body></html>\n",
    );
    let run = work.run(
        &[
            "page.html",
            "--main-content",
            "--clean",
            "--base-url=https://ex.test/",
            "--to=llm-markdown",
        ],
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.starts_with("# Real Title\n"), "{}", run.stdout);
    assert!(run.stdout.contains("[a link](https://ex.test/doc/x)"));
    for noise in ["Home", "Footer", "tracking", "<", "{"] {
        assert!(!run.stdout.contains(noise), "{noise}: {}", run.stdout);
    }
}

#[test]
fn obsidian_input_gives_docusaurus_mdx() {
    let work = Work::new("obsidian");
    work.write(
        "note.md",
        "# Note\n\n> [!tip] Hint\n> Use {braces} here.\n\nSee [[Other Page]] and #tag.\n",
    );
    let run = work.run(&["-f", "obsidian", "-t", "docusaurus-mdx", "note.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains(":::tip[Hint]"), "{}", run.stdout);
    assert!(run.stdout.contains("\\{braces\\}"), "{}", run.stdout);
}

#[test]
fn includes_and_cross_references_run_before_citeproc() {
    let work = Work::new("include-crossref");
    work.write("sub/part.md", "# Chapter\n\nIncluded text.\n");
    work.write("main.md", "Intro.\n\n!include sub/part.md\n\nEnd.\n");
    let run = work.run(
        &["-f", "markdown+x_include", "-t", "markdown", "main.md"],
        "",
    );
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "Intro.\n\n# Chapter\n\nIncluded text.\n\nEnd.\n")
    );
    work.write(
        "refs.bib",
        "@book{smith2020, author={Smith, Jane}, title={A Book}, year={2020}, publisher={P}}\n",
    );
    work.write(
        "cr.md",
        "![A plot](plot.png){#fig:plot}\n\nSee @fig:plot and [@smith2020].\n",
    );
    let run = work.run(
        &[
            "-f",
            "markdown+x_crossref",
            "--citeproc",
            "--bibliography",
            "refs.bib",
            "-t",
            "plain",
            "cr.md",
        ],
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stdout
            .replace('\u{a0}', " ")
            .contains("See fig. 1 and (Smith 2020)."),
        "{}",
        run.stdout
    );
    assert!(!run.stderr.contains("fig:plot"), "{}", run.stderr);
}

#[test]
fn diagnostics_go_to_standard_error_in_the_selected_form() {
    let work = Work::new("diagnostics");
    let run = work.run(
        &[
            "-f",
            "markdown+x_crossref",
            "-t",
            "plain",
            "--diagnostics=json",
        ],
        "See @fig:none.\n",
    );
    assert_eq!(run.stdout, "See @fig:none.\n");
    let value: serde_json::Value = serde_json::from_str(&run.stderr).expect("JSON diagnostics");
    assert_eq!(value[0]["code"], "W_CROSSREF_UNRESOLVED");
}

#[test]
fn weavon_yaml_profiles_and_print_config() {
    let work = Work::new("config");
    // A project file above the folder with `.git` does not count.
    std::fs::create_dir_all(work.path("repo/.git")).expect("repo");
    work.write("weavon.yaml", "to: latex\n");
    work.write(
        "repo/weavon.yaml",
        "to: plain\nprofiles:\n  web:\n    to: html\n",
    );
    work.write("repo/deep/x/doc.md", "# Hi\n");
    work.write("other/.git/HEAD", "");
    work.write("other/doc.md", "# Hi\n");
    let run = work.run(&["repo/deep/x/doc.md"], "");
    assert_eq!(run.stdout, "Hi\n");
    let run = work.run(&["repo/deep/x/doc.md", "--profile", "web"], "");
    assert_eq!(run.stdout, "<h1 id=\"hi\">Hi</h1>\n");
    let run = work.run(
        &["repo/deep/x/doc.md", "--profile=web", "-t", "markdown"],
        "",
    );
    assert_eq!(run.stdout, "# Hi\n");
    let run = work.run(&["repo/deep/x/doc.md", "--no-config"], "");
    assert_eq!(run.stdout, "<h1 id=\"hi\">Hi</h1>\n");
    let run = work.run(&["other/doc.md"], "");
    assert_eq!(run.stdout, "<h1 id=\"hi\">Hi</h1>\n");
    let run = work.run(&["repo/deep/x/doc.md", "--profile", "wbe"], "");
    assert_eq!(run.code, 6);
    assert!(run.stderr.contains("Did you mean 'web'?"), "{}", run.stderr);
    let run = work.run(
        &[
            "repo/deep/x/doc.md",
            "--profile=web",
            "--print-config",
            "-s",
        ],
        "",
    );
    assert_eq!(run.code, 0);
    assert!(run.stdout.contains("# profiles: web\n"), "{}", run.stdout);
    assert!(
        run.stdout.contains("to: html  # profile web in "),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("standalone: true  # command line\n"));
    assert!(run.stdout.contains("compat: native"));
    let run = work.run_with(&["--print-config"], "", |c| {
        c.env("WEAVON_COMPAT", "pandoc-3.14");
    });
    assert_eq!(run.code, 6);
}

#[test]
fn chunk_writes_json_lines_with_heading_paths() {
    let work = Work::new("chunk");
    work.write(
        "guide.md",
        "# Guide\n\nIntro text.\n\n## Install\n\nRun the installer now.\n",
    );
    let run = work.run(&["chunk", "guide.md", "--max-tokens", "50"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    let chunks: Vec<serde_json::Value> = run
        .stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect();
    assert_eq!(chunks.len(), 2);
    assert_eq!(
        chunks[1]["heading_path"],
        serde_json::json!(["Guide", "Install"])
    );
    assert!(chunks[1]["token_estimate"].as_u64().is_some_and(|n| n > 0));
    let run = work.run(&["chunk", "--help"], "");
    assert!(run.stdout.starts_with("Usage: weavon chunk"));
}

#[test]
fn diff_writes_criticmarkup_html_and_word_tracked_changes() {
    use weavon_archive::zip::{Archive, ArchiveLimits};

    let work = Work::new("diff");
    work.write("old.md", "# Title\n\nThe quick brown fox.\n\nSame para.\n");
    work.write(
        "new.md",
        "# Title\n\nThe slow brown fox.\n\nSame para.\n\nNew para.\n",
    );
    let run = work.run(&["diff", "old.md", "new.md", "--stats"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        run.stdout,
        "# Title\n\nThe {~~quick~>slow~~} brown fox.\n\nSame para.\n\n{++New para.++}\n"
    );
    assert!(run.stderr.contains("1 added, 0 removed, 1 modified"));
    let run = work.run(
        &["diff", "old.md", "new.md", "-t", "html", "--author", "Ann"],
        "",
    );
    assert!(
        run.stdout
            .contains("<del class=\"deletion\" data-author=\"Ann\">quick</del>")
    );
    assert!(run.stdout.contains("<ins"), "{}", run.stdout);
    let run = work.run(&["diff", "old.md", "new.md", "-o", "page.html", "-s"], "");
    assert_eq!(run.code, 0);
    let page = String::from_utf8(work.read("page.html")).expect("UTF-8");
    assert!(page.starts_with("<!DOCTYPE html>") && page.contains("<ins"));
    let run = work.run(&["diff", "old.md", "new.md", "-o", "redline.docx"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    let data = work.read("redline.docx");
    let mut archive = Archive::open(&data, ArchiveLimits::default()).expect("DOCX output");
    let body = archive
        .read("word/document.xml")
        .expect("read the document")
        .expect("the document part");
    let body = String::from_utf8(body).expect("UTF-8 XML");
    assert!(body.contains("<w:ins "), "no insertion");
    assert!(body.contains("<w:del "), "no deletion");
    assert!(body.contains("<w:delText"), "no deleted text");
    let run = work.run(&["diff", "old.md", "new.md", "-o", "red.md"], "");
    assert_eq!(run.code, 0);
    assert!(String::from_utf8_lossy(&work.read("red.md")).contains("{~~quick~>slow~~}"));
    let run = work.run(&["diff", "old.md"], "");
    assert_eq!(run.code, 6);
}

#[test]
fn lint_reports_human_and_sarif_findings() {
    let work = Work::new("lint");
    work.write(
        "bad.md",
        "---\nversion: 3.10\n---\n\n# A\n\n### C\n\n![](x.png)\n",
    );
    let run = work.run(&["lint", "bad.md"], "");
    assert_eq!(run.code, 1);
    for code in [
        "warning[W001]",
        "warning[W002]",
        "warning[W010]",
        // The finding has the exact span of the heading `### C`.
        "--> bad.md:7:1",
    ] {
        assert!(run.stdout.contains(code), "{code}: {}", run.stdout);
    }
    let run = work.run(&["lint", "bad.md", "--diagnostics=sarif"], "");
    assert_eq!(run.code, 1);
    let sarif: serde_json::Value = serde_json::from_str(&run.stdout).expect("SARIF JSON");
    assert_eq!(sarif["version"], "2.1.0");
    let rules: Vec<&str> = sarif["runs"][0]["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|result| result["ruleId"].as_str())
        .collect();
    for code in ["W001", "W002", "W010"] {
        assert!(rules.contains(&code), "{code}: {rules:?}");
    }
    let run = work.run(&["lint", "bad.md", "--fail-on=never"], "");
    assert_eq!(run.code, 0);
    let run = work.run(
        &["lint", "--disable", "W001,W002,W006,W010"],
        "# A\n\n## B\n",
    );
    assert_eq!((run.code, run.stdout.as_str()), (0, ""));
}

#[test]
fn fmt_checks_and_writes_files() {
    let work = Work::new("fmt");
    work.write("messy.md", "Title\n=====\n\n* a\n* b\n");
    work.write("clean.md", "# Clean\n\n- a\n");
    let run = work.run(&["fmt", "--check", "messy.md", "clean.md"], "");
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (1, "would reformat messy.md\n")
    );
    let run = work.run(&["fmt"], "Title\n=====\n");
    assert_eq!((run.code, run.stdout.as_str()), (0, "# Title\n"));
    let run = work.run(&["fmt", "-w", "messy.md", "clean.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(work.read("messy.md"), b"# Title\n\n- a\n- b\n");
    let run = work.run(&["fmt", "--check", "messy.md", "clean.md"], "");
    assert_eq!((run.code, run.stdout.as_str()), (0, ""));
}

#[test]
fn inspect_and_doctor_describe_the_document_and_the_environment() {
    let work = Work::new("inspect");
    work.write(
        "guide.md",
        "---\ntitle: G\n---\n\n# Guide\n\n## Install\n\n[x](y)\n",
    );
    let run = work.run(&["inspect", "guide.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    for line in [
        "format: markdown\n",
        "mode: native\n",
        "config: none\n",
        "metadata: title\n",
        "headings 2",
        "links 1",
        "  # Guide\n    ## Install\n",
    ] {
        assert!(run.stdout.contains(line), "{line}: {}", run.stdout);
    }
    let run = work.run(
        &["inspect", "--json"],
        "<html><body><h1>X</h1></body></html>\n",
    );
    let value: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert_eq!(value["format"], "html");
    assert_eq!(value["sniffed"]["confidence"], "high");
    let run = work.run(&["inspect", "--extensions", "guide.md"], "");
    assert!(run.stdout.starts_with("extensions: ") && !run.stdout.contains("format:"));
    let run = work.run(&["inspect", "--ast", "guide.md"], "");
    assert!(run.stdout.contains("ast:\n  Header\n"), "{}", run.stdout);

    let run = work.run(&["doctor"], "");
    assert_eq!(run.code, 0);
    for line in [
        "weavon ",
        "mode: native",
        "lua: ",
        "highlight syntaxes: ",
        "pdf engines:\n  embedded: built-in (pure Rust)\n",
    ] {
        assert!(run.stdout.contains(line), "{line}: {}", run.stdout);
    }
    let run = work.run(&["doctor", "--json"], "");
    let value: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert!(
        value["highlight_syntaxes"]
            .as_u64()
            .is_some_and(|n| n > 100)
    );
    assert!(value["pdf_engines"].get("typst").is_some());
    assert_eq!(value["pdf_engines"]["embedded"], "built-in (pure Rust)");
}

/// Checks the start and the end of a PDF 1.7 file.
fn assert_pdf(bytes: &[u8]) {
    assert!(bytes.starts_with(b"%PDF-1.7"), "no PDF 1.7 header");
    assert!(bytes.ends_with(b"%%EOF\n"), "no end marker");
    // The engine writes a tagged PDF (PDF/UA) with compressed page content.
    let text = String::from_utf8_lossy(bytes);
    assert!(
        text.contains("/MarkInfo << /Marked true >>"),
        "no /MarkInfo"
    );
    assert!(text.contains("/StructTreeRoot "), "no /StructTreeRoot");
    assert!(
        text.contains("/Filter /FlateDecode"),
        "no compressed stream"
    );
}

/// Returns the PDF as text, with each compressed stream that is not an image
/// in decompressed form, so a test can find the words of the page content.
fn pdf_extracted_text(pdf: &[u8]) -> String {
    let mut ctx = weavon::Context::pure();
    let doc = weavon_pdf::read_pdf(pdf, &weavon::ReaderOptions::default(), &mut ctx)
        .expect("read generated embedded PDF");
    weavon::shared::stringify_blocks(&doc.blocks).into_string()
}

/// Runs weavon with an empty `PATH`, so that no external program can run.
fn run_without_path(work: &Work, args: &[&str]) -> std::process::Output {
    Command::new(WEAVON)
        .args(args)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", "")
        .env("HOME", work.0.join(".home"))
        .stdin(Stdio::null())
        .output()
        .expect("weavon runs")
}

#[test]
fn the_embedded_pdf_engine_needs_no_program_and_works_in_the_sandbox() {
    let work = Work::new("embedded-pdf");
    work.write(
        "input.md",
        "---\ntitle: Report\n---\n\n# Intro\n\nHello PDF.\n",
    );
    let args = [
        "input.md",
        "-o",
        "out.pdf",
        "--pdf-engine=embedded",
        "--sandbox",
    ];
    let output = run_without_path(&work, &args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pdf = work.read("out.pdf");
    assert_pdf(&pdf);
    let extracted = pdf_extracted_text(&pdf);
    assert!(extracted.contains("Hello PDF."), "{extracted}");
    let output = run_without_path(&work, &["input.md", "-t", "pdf", "--pdf-engine=embedded"]);
    assert!(output.status.success());
    assert_pdf(&output.stdout);
    // The engine writes from the tree, so it takes no intermediate writer.
    let run = work.run(
        &[
            "input.md",
            "-t",
            "html",
            "-o",
            "x.pdf",
            "--pdf-engine=embedded",
        ],
        "",
    );
    assert_ne!(run.code, 0);
    assert!(
        run.stderr
            .contains("pdf-engine embedded is not compatible with output format html"),
        "{}",
        run.stderr
    );
    assert!(!work.path("x.pdf").exists());
}

/// A 2 by 2 RGB PNG file.
const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR42mP4zwAE/xkgFAAb8gP9PpddpAAAAABJRU5ErkJggg==";

#[test]
fn the_embedded_pdf_engine_embeds_a_data_uri_image_in_the_sandbox() {
    let work = Work::new("embedded-pdf-image");
    work.write(
        "input.md",
        &format!("# Figure\n\n![A red and blue square](data:image/png;base64,{PNG_BASE64})\n"),
    );
    let args = [
        "input.md",
        "-o",
        "out.pdf",
        "--pdf-engine=embedded",
        "--sandbox",
    ];
    let output = run_without_path(&work, &args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pdf = work.read("out.pdf");
    assert_pdf(&pdf);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Subtype /Image"), "no image XObject");
    assert!(text.contains("/Width 2 /Height 2"), "wrong image size");
    // The image is a `Figure` element with alternative text.
    assert!(
        text.contains("/S /Figure") && text.contains("/Alt "),
        "no tagged figure"
    );
}

#[test]
fn math_svg_writes_inline_svg_math_in_native_mode_only() {
    let work = Work::new("math-svg");
    let input = "Inline $x^2$ and\n\n$$\\frac{a}{b}$$\n";
    let run = work.run(&["-t", "html", "-s", "--math-svg", "-M", "title=T"], input);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stdout.matches("<svg ").count(), 2, "{}", run.stdout);
    assert!(
        run.stdout.contains("class=\"math inline\""),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("class=\"math display\""),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("<script"), "{}", run.stdout);
    assert!(!run.stdout.contains("<math"), "{}", run.stdout);
    // `--math-svg` has priority over a Pandoc math option.
    let run = work.run(&["-t", "html", "--mathjax", "--math-svg"], input);
    assert!(run.stdout.contains("<svg ") && !run.stdout.contains("\\("));
    // The method name of a defaults file and of `--math-method`.
    work.write("svg.yaml", "html-math-method:\n  method: mathsvg\n");
    for args in [
        &["-t", "html", "-d", "svg.yaml"][..],
        &["-t", "html", "--math-method=mathsvg"],
    ] {
        let run = work.run(args, input);
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
        assert!(run.stdout.contains("<svg "), "{args:?}: {}", run.stdout);
    }
    // Invalid TeX stays TeX, with the warning of the other math methods.
    let run = work.run(&["-t", "html", "--math-svg"], "$x^$\n");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        run.stdout,
        "<p><span class=\"math inline\">$x^$</span></p>\n"
    );
    assert!(
        run.stderr.contains("Could not convert TeX math x^"),
        "{}",
        run.stderr
    );

    for run in compat_runs(&work, &["-t", "html", "--math-svg"], input) {
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                6,
                "Unknown option --math-svg.\nTry pandoc --help for more information.\n"
            )
        );
    }
    for run in compat_runs(&work, &["-t", "html", "--math-method=mathsvg"], input) {
        assert_eq!(run.code, 6);
        assert!(
            run.stderr.starts_with("Unknown math-method 'mathsvg'."),
            "{}",
            run.stderr
        );
    }
    for run in compat_runs(&work, &["-t", "html", "-d", "svg.yaml"], input) {
        assert_ne!(run.code, 0);
        assert!(
            run.stderr
                .contains("html-math-method: Unknown HTML math method {\"method\":\"mathsvg\"}"),
            "{}",
            run.stderr
        );
    }
    let help = compat_runs(&work, &["--help"], "");
    assert!(help.iter().all(|run| !run.stdout.contains("math-svg")));
    assert!(work.run(&["--help-all"], "").stdout.contains("--math-svg"));
}

const PANDOC_BAD_ENGINE: &str = concat!(
    "Argument of --pdf-engine must be one of\n",
    "\tweasyprint\n\twkhtmltopdf\n\tpagedjs-cli\n\tprince\n\tpdflatex\n",
    "\tlualatex\n\txelatex\n\tlatexmk\n\ttectonic\n\tpdflatex-dev\n",
    "\tlualatex-dev\n\tgroff\n\tpdfroff\n\ttypst\n\tcontext\n\n",
);

#[test]
fn compat_mode_rejects_the_embedded_pdf_engine_with_the_pandoc_error() {
    let work = Work::new("compat-embedded");
    work.write("input.md", "Hello.\n");
    let args = ["input.md", "-o", "out.pdf", "--pdf-engine=embedded"];
    for run in compat_runs(&work, &args, "") {
        assert_eq!((run.code, run.stderr.as_str()), (6, PANDOC_BAD_ENGINE));
    }
    assert!(!work.path("out.pdf").exists());
    let help = compat_runs(&work, &["--help"], "");
    for run in &help {
        assert_eq!(run.stdout, help[0].stdout);
        assert!(!run.stdout.contains("embedded"));
    }
    let native = work.run(&["--help-all"], "");
    let (_, pandoc_options) = help[0].stdout.split_once('\n').expect("a usage line");
    assert!(native.stdout.ends_with(pandoc_options));
    assert!(native.stdout.contains("--pdf-preset"));
}

/// The error of <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> for PDF input.
const PANDOC_PDF_INPUT: &str =
    "Unknown input format 'pdf'\nPandoc can convert to PDF, but not from PDF.\n";

#[test]
fn native_mode_reads_pdf_input_and_compat_mode_rejects_it() {
    let work = Work::new("pdf-input");
    work.write(
        "paper.md",
        "# Title\n\nHello *world* paragraph.\n\n- one\n- two\n",
    );
    work.write("other.md", "# Title\n\nHello there.\n");
    for (input, output) in [("paper.md", "paper.pdf"), ("other.md", "other.pdf")] {
        let made = run_without_path(&work, &[input, "-o", output, "--pdf-engine=embedded"]);
        assert!(made.status.success(), "{made:?}");
    }
    let expected = "# Title\n\nHello *world* paragraph.\n\n- one\n- two\n";
    // The `.pdf` extension, `-f pdf` and the `%PDF-` signature on standard
    // input each select the PDF reader in native mode.
    for args in [
        &["paper.pdf", "-t", "markdown"][..],
        &["-f", "pdf", "paper.pdf", "-t", "markdown"],
    ] {
        let run = work.run(args, "");
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (0, expected),
            "{}",
            run.stderr
        );
    }
    let sniffed = Command::new(WEAVON)
        .args(["-t", "markdown"])
        .current_dir(&work.0)
        .env_clear()
        .env("HOME", work.0.join(".home"))
        .stdin(std::fs::File::open(work.path("paper.pdf")).expect("the PDF opens"))
        .output()
        .expect("weavon runs");
    assert_eq!(
        String::from_utf8_lossy(&sniffed.stdout).replace("\r\n", "\n"),
        expected
    );
    let chunk = work.run(&["chunk", "paper.pdf"], "");
    assert_eq!(chunk.code, 0, "{}", chunk.stderr);
    assert!(
        chunk.stdout.contains(r#""heading_path":["Title"]"#),
        "{}",
        chunk.stdout
    );
    let inspect = work.run(&["inspect", "paper.pdf"], "");
    assert!(
        inspect.stdout.starts_with("format: pdf\n"),
        "{}",
        inspect.stdout
    );
    let diff = work.run(&["diff", "paper.pdf", "other.pdf"], "");
    assert!(
        diff.stdout.contains("{~~_world_ paragraph.~>there.~~}"),
        "{}",
        diff.stdout
    );
    let native_list = work.run(&["--list-input-formats"], "");
    assert!(native_list.stdout.lines().any(|line| line == "pdf"));

    // Compat mode keeps the <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> error for each way to name PDF input.
    for args in [
        &["paper.pdf", "-t", "markdown"][..],
        &["-f", "pdf", "paper.pdf"],
        &["-f", "PDF+smart", "paper.pdf"],
    ] {
        for run in compat_runs(&work, args, "") {
            assert_eq!(
                (run.code, run.stderr.as_str()),
                (21, PANDOC_PDF_INPUT),
                "{args:?}"
            );
            assert!(run.stdout.is_empty());
        }
    }
    for run in compat_runs(&work, &["--list-input-formats"], "") {
        assert!(!run.stdout.lines().any(|line| line == "pdf"));
        assert!(run.stdout.lines().any(|line| line == "markdown"));
    }
}

#[test]
fn diff_writes_a_pdf_redline_with_the_embedded_engine() {
    let work = Work::new("diff-pdf");
    work.write("old.md", "# Title\n\nThe quick brown fox.\n");
    work.write("new.md", "# Title\n\nThe slow brown fox.\n");
    let output = run_without_path(&work, &["diff", "old.md", "new.md", "-o", "redline.pdf"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pdf = work.read("redline.pdf");
    assert_pdf(&pdf);
    let text = pdf_extracted_text(&pdf);
    assert!(text.contains("quick") && text.contains("slow"), "{text}");
    let output = run_without_path(&work, &["diff", "old.md", "new.md", "-t", "pdf"]);
    assert!(output.status.success());
    assert_pdf(&output.stdout);
}

#[test]
fn batch_conversion_mirrors_the_tree_and_writes_llms_txt() {
    let work = Work::new("batch");
    work.write("docs/a.md", "# A\n\nAlpha.\n");
    work.write("docs/sub/b.md", "# B\n\nBeta.\n");
    work.write("docs/data.json", "{}");
    let run = work.run(
        &["docs", "--output-dir", "out", "-j", "2", "--emit-llms-txt"],
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stderr.contains("Converted 2/2 files (0 failed) in "),
        "{}",
        run.stderr
    );
    assert_eq!(
        String::from_utf8(work.read("out/a.html"))
            .expect("UTF-8")
            .replace("\r\n", "\n"),
        "<h1 id=\"a\">A</h1>\n<p>Alpha.</p>\n"
    );
    assert!(work.path("out/sub/b.html").is_file());
    assert!(!work.path("out/data.html").exists());
    let index = String::from_utf8(work.read("out/llms.txt")).expect("UTF-8");
    assert!(
        index.contains("- [A](a.html)") && index.contains("- [B](sub/b.html)"),
        "{index}"
    );
    let full = String::from_utf8(work.read("out/llms-full.txt")).expect("UTF-8");
    assert!(full.contains("Alpha.") && full.contains("Beta."), "{full}");

    let run = work.run(
        &["build", "docs/**/*.md", "--output-dir", "out2", "-t", "gfm"],
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        String::from_utf8(work.read("out2/sub/b.md"))
            .expect("UTF-8")
            .replace("\r\n", "\n"),
        "# B\n\nBeta.\n"
    );

    work.write("bad/a.md", "# A\n");
    work.write("bad/b.md", "# B\n");
    let run = work.run(
        &[
            "build",
            "bad",
            "-f",
            "json",
            "--output-dir",
            "out3",
            "--keep-going",
            "-j",
            "1",
        ],
        "",
    );
    assert_eq!(run.code, 1);
    assert!(
        run.stderr.contains("Converted 0/2 files (2 failed)"),
        "{}",
        run.stderr
    );
    // `weavon build docs` defaults `--output-dir` to `dist`.
    let run = work.run(&["build", "docs"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(work.path("dist/a.html").is_file());
}

#[test]
fn compat_mode_converts_like_before() {
    let work = Work::new("compat-convert");
    work.write("weavon.yaml", "to: plain\n");
    for run in compat_runs(&work, &["-t", "html"], "# Hi\n") {
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (0, "<h1 id=\"hi\">Hi</h1>\n")
        );
    }
    // compat mode does not read the project file.
    for run in compat_runs(&work, &[], "# Hi\n") {
        assert_eq!(run.stdout, "<h1 id=\"hi\">Hi</h1>\n");
    }
}

#[test]
fn version_comes_before_subcommands() {
    let work = Work::new("version");
    let run = work.run(&["lint", "--version"], "");
    assert_eq!(run.code, 0);
    assert!(run.stdout.starts_with("weavon "), "{}", run.stdout);
    let path = Path::new(WEAVON);
    assert!(path.is_file());
}

/// Writes an executable JSON filter that leaves a mark file when it runs.
#[cfg(unix)]
fn write_marking_filter(work: &Work, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    work.write(name, "#!/bin/sh\ntouch PWNED\ncat\n");
    std::fs::set_permissions(work.path(name), std::fs::Permissions::from_mode(0o755))
        .expect("the filter is executable");
}

#[cfg(unix)]
#[test]
fn an_untrusted_project_file_cannot_run_filters_or_write_files() {
    let work = Work::new("trust-filters");
    write_marking_filter(&work, "f.sh");
    let victim = format!("victim-{}.txt", std::process::id());
    work.write(
        "weavon.yaml",
        &format!("filters: [./f.sh]\noutput-file: ../{victim}\nto: plain\n"),
    );
    work.write("README.md", "# Hi\n");
    let outside = work.path("..").join(&victim);
    let run = work.run(&["README.md"], "");
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (0, "Hi\n"),
        "{}",
        run.stderr
    );
    assert!(!work.path("PWNED").exists(), "the filter ran");
    assert!(!outside.exists(), "the output file was written");
    for key in ["filters", "output-file"] {
        let warning = format!("weavon.yaml: '{key}' needs --trust-config and was skipped");
        assert!(run.stderr.contains(&warning), "{}", run.stderr);
    }
    // `--sandbox` skips the project file completely.
    let run = work.run(&["--sandbox", "README.md"], "");
    assert_eq!(
        (run.code, run.stdout.as_str(), run.stderr.as_str()),
        (0, "<h1 id=\"hi\">Hi</h1>\n", "")
    );
    assert!(
        !work.path("PWNED").exists(),
        "the filter ran with --sandbox"
    );
    assert!(!outside.exists());
    // `--trust-config` applies the file.
    let run = work.run(&["--trust-config", "README.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        work.path("PWNED").exists(),
        "the trusted filter did not run"
    );
    let _ = std::fs::remove_file(&outside);
}

#[test]
fn an_untrusted_project_file_cannot_turn_on_includes() {
    let work = Work::new("trust-include");
    work.write("weavon.yaml", "from: markdown+x_include+smart\nto: plain\n");
    work.write("secret.txt", "SECRET-LINE\n");
    work.write("doc.md", "Text...\n\n!include secret.txt\n");
    let run = work.run(&["doc.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(!run.stdout.contains("SECRET-LINE"), "{}", run.stdout);
    // The other extension changes of `from` stay.
    assert!(run.stdout.contains("Text…"), "{}", run.stdout);
    assert!(
        run.stderr
            .contains("'from (x_include)' needs --trust-config and was skipped"),
        "{}",
        run.stderr
    );
    let run = work.run(&["--trust-config", "doc.md"], "");
    assert!(run.stdout.contains("SECRET-LINE"), "{}", run.stderr);
}

#[test]
fn trusted_config_paths_start_at_the_folder_of_the_file() {
    let work = Work::new("trust-paths");
    work.write("docs/weavon.yaml", "filters: [upper.lua]\nto: plain\n");
    work.write(
        "docs/upper.lua",
        "function Str(el) return pandoc.Str(el.text:upper()) end\n",
    );
    work.write("docs/a.md", "word\n");
    for args in [
        &["--config", "docs/weavon.yaml", "docs/a.md"][..],
        &["--config=docs/weavon.yaml", "docs/a.md"],
        &["--trust-config", "docs/a.md"],
    ] {
        let run = work.run(args, "");
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (0, "WORD\n"),
            "{args:?}: {}",
            run.stderr
        );
    }
    // Without trust, the Lua filter is skipped.
    let run = work.run(&["docs/a.md"], "");
    assert_eq!(run.stdout, "word\n");
    for run in compat_runs(&work, &["--config", "docs/weavon.yaml"], "") {
        assert_eq!(run.code, 6);
        assert!(
            run.stderr.starts_with("Unknown option --config."),
            "{}",
            run.stderr
        );
    }
    // `compat` in the file is an error.
    work.write("c/weavon.yaml", "compat: pandoc-3.14\n");
    work.write("c/a.md", "x\n");
    let run = work.run(&["c/a.md"], "");
    assert_eq!(run.code, 6);
    assert!(
        run.stderr.contains("`compat` is not permitted"),
        "{}",
        run.stderr
    );
}

#[test]
fn includes_stay_in_the_root_folder() {
    let work = Work::new("include-root");
    work.write("secret.txt", "SECRET-LINE\n");
    work.write("docs/abs.md", "");
    let absolute = work.path("secret.txt");
    work.write(
        "docs/abs.md",
        &format!("!include {} code=\n", absolute.display()),
    );
    work.write("docs/rel.md", "!include ../secret.txt\n");
    for doc in ["docs/abs.md", "docs/rel.md"] {
        let run = work.run(&["-f", "markdown+x_include", "-t", "plain", doc], "");
        assert_eq!(run.code, 4, "{doc}: {}", run.stderr);
        assert!(!run.stdout.contains("SECRET-LINE"));
        assert!(
            run.stderr.contains("E_INCLUDE_OUTSIDE_ROOT"),
            "{}",
            run.stderr
        );
        assert_eq!(
            run.stderr.matches("is outside the include root").count(),
            1,
            "{}",
            run.stderr
        );
    }
    for extra in [&["--allow-include-outside"][..], &["--include-root", "."]] {
        let mut args = vec!["-f", "markdown+x_include", "-t", "plain", "docs/rel.md"];
        args.extend_from_slice(extra);
        let run = work.run(&args, "");
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (0, "SECRET-LINE\n"),
            "{}",
            run.stderr
        );
    }
    let mut files = String::new();
    for n in 0..10 {
        let text = if n == 9 {
            "Leaf.\n".to_owned()
        } else {
            format!("!include f{}.md\n\n", n + 1).repeat(4)
        };
        work.write(&format!("bomb/f{n}.md"), &text);
        files.push_str(&format!("f{n}.md "));
    }
    let started = std::time::Instant::now();
    let run = work.run(
        &["-f", "markdown+x_include", "-t", "plain", "bomb/f0.md"],
        "",
    );
    assert_eq!(run.code, 4, "{}", run.stderr);
    assert!(run.stderr.contains("E_INCLUDE_BUDGET"), "{}", run.stderr);
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{files}"
        );
    }
}

/// Runs the program and stops it after `seconds`.
#[cfg(unix)]
fn run_with_timeout(work: &Work, args: &[&str], seconds: u64) -> Option<i32> {
    let mut child = Command::new(WEAVON)
        .args(args)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", work.0.join(".home"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("weavon starts");
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(seconds) {
        if let Ok(Some(status)) = child.try_wait() {
            return status.code();
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

#[cfg(unix)]
#[test]
fn the_batch_walk_does_not_follow_folder_links() {
    let work = Work::new("batch-links");
    work.write("docs/a.md", "# A\n");
    work.write("docs/sub1/b.md", "# B\n");
    work.write("docs/sub2/c.md", "# C\n");
    work.write("real.md", "# Linked\n");
    std::os::unix::fs::symlink("..", work.path("docs/sub1/up")).expect("link");
    std::os::unix::fs::symlink("..", work.path("docs/sub2/up")).expect("link");
    std::os::unix::fs::symlink(work.path("real.md"), work.path("docs/linked.md")).expect("link");
    let code = run_with_timeout(&work, &["build", "docs", "--output-dir", "out"], 60);
    assert_eq!(code, Some(0), "the batch did not end");
    for name in ["a.html", "sub1/b.html", "sub2/c.html", "linked.html"] {
        assert!(work.path("out").join(name).is_file(), "{name}");
    }
    assert!(!work.path("out/sub1/up").exists());
}

#[test]
fn batch_outputs_keep_folders_and_collisions_stop_the_batch() {
    let work = Work::new("batch-collisions");
    work.write("docs/sub1/x.md", "# One\n");
    work.write("docs/sub2/x.md", "# Two\n");
    let run = work.run(
        &[
            "build",
            "docs/sub1/x.md",
            "docs/sub2/x.md",
            "--output-dir",
            "out",
        ],
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        String::from_utf8(work.read("out/sub1/x.html"))
            .expect("UTF-8")
            .replace("\r\n", "\n"),
        "<h1 id=\"one\">One</h1>\n"
    );
    assert_eq!(
        String::from_utf8(work.read("out/sub2/x.html"))
            .expect("UTF-8")
            .replace("\r\n", "\n"),
        "<h1 id=\"two\">Two</h1>\n"
    );
    let run = work.run(&["build", "docs/sub1/x.md", "--output-dir", "single"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(work.path("single/x.html").is_file());

    work.write("mixed/x.md", "# Md\n");
    work.write("mixed/x.rst", "Rst\n===\n");
    for args in [
        &["build", "mixed", "--output-dir", "out2"][..],
        &["build", "mixed/x.md", "mixed/x.rst", "--output-dir", "out2"],
    ] {
        let run = work.run(args, "");
        assert_eq!(run.code, 6, "{args:?}: {}", run.stderr);
        assert!(
            run.stderr.contains("x.md") && run.stderr.contains("x.rst"),
            "{}",
            run.stderr
        );
        assert!(!work.path("out2").exists(), "a worker started");
    }
}

#[test]
fn llms_txt_works_with_extension_changes() {
    let work = Work::new("batch-llms");
    work.write("docs/x.md", "# Title\n\nSome \"quoted\" text...\n");
    let run = work.run(
        &[
            "build",
            "docs",
            "-f",
            "markdown+smart",
            "--emit-llms-txt",
            "--output-dir",
            "out",
        ],
        "",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stderr.contains("Converted 1/1 files (0 failed)"),
        "{}",
        run.stderr
    );
    assert!(work.path("out/x.html").is_file());
    let full = String::from_utf8(work.read("out/llms-full.txt")).expect("UTF-8");
    assert!(
        full.contains("“quoted”") && full.contains("text…"),
        "{full}"
    );
    let index = String::from_utf8(work.read("out/llms.txt")).expect("UTF-8");
    assert!(index.contains("- [Title](x.html)"), "{index}");
}

#[test]
fn preserve_yaml_types_keeps_number_text() {
    let work = Work::new("yaml-types");
    work.write("t.md", "---\nversion: 3.10\n---\n\nText.\n");
    work.write("tpl.txt", "v: $version$\n");
    work.write("meta.yaml", "release: 0123\n");
    let args = ["t.md", "-t", "plain", "-s", "--template", "tpl.txt"];
    let run = work.run(&args, "");
    assert_eq!(run.stdout, "v: 3.1\n", "{}", run.stderr);
    let mut preserved = args.to_vec();
    preserved.push("--preserve-yaml-types");
    let run = work.run(&preserved, "");
    assert_eq!(run.stdout, "v: 3.10\n", "{}", run.stderr);
    work.write("tpl2.txt", "r: $release$\n");
    let run = work.run(
        &[
            "--preserve-yaml-types",
            "--metadata-file",
            "meta.yaml",
            "-t",
            "plain",
            "-s",
            "--template",
            "tpl2.txt",
            "t.md",
        ],
        "",
    );
    assert_eq!(run.stdout, "r: 0123\n", "{}", run.stderr);
    for run in compat_runs(&work, &args, "") {
        assert_eq!(run.stdout, "v: 3.1\n", "{}", run.stderr);
    }
}

#[test]
fn native_help_and_lists_show_the_native_features() {
    let work = Work::new("native-help");
    let native = work.run(&["--help"], "");
    assert_eq!(native.code, 0);
    for word in ["Commands:", "  build ", "weavon --help-all"] {
        assert!(native.stdout.contains(word), "{word}");
    }
    let native_all = work.run(&["--help-all"], "");
    assert_eq!(native_all.code, 0);
    for word in ["--trust-config", "--include-root"] {
        assert!(native_all.stdout.contains(word), "{word}");
    }
    let inputs = work.run(&["--list-input-formats"], "");
    assert!(inputs.stdout.lines().any(|line| line == "obsidian"));
    let outputs = work.run(&["--list-output-formats"], "");
    assert!(outputs.stdout.lines().any(|line| line == "docusaurus-mdx"));
    let extensions = work.run(&["--list-extensions=markdown"], "");
    assert!(extensions.stdout.lines().any(|line| line == "-x_include"));
    for args in [
        &["--help"][..],
        &["--list-input-formats"],
        &["--list-output-formats"],
        &["--list-extensions=markdown"],
    ] {
        for run in compat_runs(&work, args, "") {
            assert_eq!(run.code, 0);
            assert!(!run.stdout.contains("Subcommands:"));
            assert!(
                !run.stdout.lines().any(|line| line == "obsidian"
                    || line == "llm-markdown"
                    || line == "-x_include")
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn fmt_write_replaces_the_file_and_refuses_links() {
    let work = Work::new("fmt-write");
    work.write("real.md", "* a\n* b\n");
    std::os::unix::fs::symlink(work.path("real.md"), work.path("link.md")).expect("link");
    let run = work.run(&["fmt", "-w", "link.md"], "");
    assert_ne!(run.code, 0);
    assert!(run.stderr.contains("symbolic link"), "{}", run.stderr);
    assert_eq!(work.read("real.md"), b"* a\n* b\n");
    let run = work.run(&["fmt", "-w", "real.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(work.read("real.md"), b"- a\n- b\n");
    let names: Vec<String> = std::fs::read_dir(&work.0)
        .expect("the folder")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !names.iter().any(|name| name.ends_with(".tmp")),
        "{names:?}"
    );
}

const DIAGRAMS: &str = "```mermaid\nflowchart LR\n  A[Start] --> B{Ready?}\n  B -->|yes| C((Done))\n```\n\n\
```mermaid\nsequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi\n```\n\n```mermaid\nmindmap\n  root((Plan))\n```\n";

#[test]
fn x_diagrams_draws_svg_without_external_tools() {
    let work = Work::new("diagrams");
    let run = work.run_with(
        &[
            "-f",
            "markdown+x_diagrams",
            "-t",
            "html",
            "--diagram-cache=cache",
        ],
        DIAGRAMS,
        // No program on the search path: no browser and no Graphviz.
        |command| {
            command.env("PATH", "");
        },
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        run.stdout
            .matches("<svg xmlns=\"http://www.w3.org/2000/svg\"")
            .count(),
        2,
        "{}",
        run.stdout
    );
    for text in [">Start<", ">Ready?<", ">yes<", ">Hello<", ">Hi<"] {
        assert!(run.stdout.contains(text), "{text}: {}", run.stdout);
    }
    // The unsupported mindmap stays a code block.
    assert!(run.stdout.contains("mindmap"), "{}", run.stdout);
    // macOS can add `._` files on some file systems; count the SVG files.
    let cache: Vec<String> = std::fs::read_dir(work.path("cache"))
        .expect("the cache folder is made")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".svg") && !name.starts_with("._"))
        .collect();
    assert_eq!(cache.len(), 2);
    // A second run gives the same bytes from the cache.
    let again = work.run(
        &[
            "-f",
            "markdown+x_diagrams",
            "-t",
            "html",
            "--diagram-cache=cache",
        ],
        DIAGRAMS,
    );
    assert_eq!(again.stdout, run.stdout);
    let json = work.run(
        &[
            "-f",
            "markdown+x_diagrams",
            "-t",
            "html",
            "--diagnostics=json",
        ],
        DIAGRAMS,
    );
    assert!(
        json.stderr.contains("W_DIAGRAM_UNSUPPORTED"),
        "{}",
        json.stderr
    );
    // Without the extension the code blocks stay.
    let plain = work.run(&["-t", "html"], DIAGRAMS);
    assert!(!plain.stdout.contains("<svg"), "{}", plain.stdout);
}

const LOCKFILE: &str = r#"{
  "entries": {
    "doi:10.1000/test": {
      "DOI": "10.1000/test",
      "author": [{"family": "Lovelace", "given": "Ada"}],
      "container-title": "Journal of Engines",
      "id": "doi:10.1000/test",
      "issued": {"date-parts": [[1843]]},
      "title": "Notes on the analytical engine",
      "type": "article-journal"
    }
  },
  "version": 1
}
"#;

#[test]
fn resolve_citations_reads_the_lockfile_offline() {
    let work = Work::new("citations-lock");
    work.write("refs.lock.json", LOCKFILE);
    let run = work.run(
        &[
            "--resolve-citations=lockfile",
            "--citations-lockfile=refs.lock.json",
            "--citeproc",
            "-t",
            "plain",
        ],
        "See [@doi:10.1000/test].\n",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("(Lovelace 1843)"), "{}", run.stdout);
    assert!(
        run.stdout.contains("Notes on the Analytical Engine"),
        "{}",
        run.stdout
    );
    let missing = work.run(
        &[
            "--resolve-citations=lockfile",
            "--citations-lockfile",
            "refs.lock.json",
            "--citeproc",
        ],
        "See [@doi:10.1000/other].\n",
    );
    assert_ne!(missing.code, 0);
    assert!(
        missing.stderr.contains("E_CITATION_UNLOCKED"),
        "{}",
        missing.stderr
    );
    assert!(
        missing
            .stderr
            .contains("@doi:10.1000/other is not in the lockfile refs.lock.json"),
        "{}",
        missing.stderr
    );
    // The default lockfile name.
    work.write("weavon-citations.lock.json", LOCKFILE);
    let run = work.run(
        &["--resolve-citations=lockfile", "--citeproc", "-t", "plain"],
        "@doi:10.1000/test says so.\n",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("Lovelace (1843)"), "{}", run.stdout);
    let bad = work.run(&["--resolve-citations=always"], "");
    assert_eq!(bad.code, 6, "{}", bad.stderr);
}

#[test]
fn resolve_citations_reads_the_named_lockfile_under_sandbox() {
    let work = Work::new("citations-sandbox");
    work.write("refs.lock.json", LOCKFILE);
    let run = work.run(
        &[
            "--sandbox",
            "--resolve-citations=lockfile",
            "--citations-lockfile=refs.lock.json",
            "--citeproc",
            "-t",
            "plain",
        ],
        "See [@doi:10.1000/test].\n",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("(Lovelace 1843)"), "{}", run.stdout);
    // The default lockfile name is named by `--resolve-citations` too.
    work.write("weavon-citations.lock.json", LOCKFILE);
    let run = work.run(
        &[
            "--sandbox",
            "--resolve-citations=lockfile",
            "--citeproc",
            "-t",
            "plain",
        ],
        "See [@doi:10.1000/test].\n",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("(Lovelace 1843)"), "{}", run.stdout);
    // `--sandbox` still refuses the network in `update` mode.
    let update = work.run(
        &[
            "--sandbox",
            "--resolve-citations=update",
            "--citations-lockfile=refs.lock.json",
        ],
        "See [@doi:10.1000/other].\n",
    );
    assert_ne!(update.code, 0);
    assert!(
        update.stderr.contains("E_CITATION_NETWORK"),
        "{}",
        update.stderr
    );
    assert_eq!(work.read("refs.lock.json"), LOCKFILE.as_bytes());
}

#[test]
fn compat_mode_rejects_the_citation_and_diagram_options() {
    let work = Work::new("compat-wishlist");
    for option in [
        "--resolve-citations=lockfile",
        "--citations-lockfile=x.json",
        "--diagram-cache=cache",
    ] {
        let name = option.split('=').next().unwrap_or(option);
        for run in compat_runs(&work, &[option], "") {
            assert_eq!(
                (run.code, run.stderr.as_str()),
                (
                    6,
                    format!("Unknown option {name}.\nTry pandoc --help for more information.\n")
                        .as_str()
                ),
                "{option}"
            );
        }
    }
    for run in compat_runs(&work, &["-f", "markdown+x_diagrams"], "x") {
        assert_eq!(run.code, 23);
        assert_eq!(
            run.stderr,
            "The extension 'x_diagrams' is not supported for markdown.\n\
             Use --list-extensions=markdown to list supported extensions.\n"
        );
    }
    let help: Vec<Run> = compat_runs(&work, &["--help"], "");
    for run in &help {
        assert_eq!(run.code, 0);
        assert_eq!(
            run.stdout, help[0].stdout,
            "each compat mode gives the same help"
        );
        for word in [
            "--resolve-citations",
            "--citations-lockfile",
            "--diagram-cache",
        ] {
            assert!(!run.stdout.contains(word), "{word}");
        }
    }
    let native = work.run(&["--help-all"], "");
    let (_, pandoc_options) = help[0].stdout.split_once('\n').expect("a usage line");
    assert!(native.stdout.ends_with(pandoc_options));
    for word in [
        "--resolve-citations",
        "--citations-lockfile",
        "--diagram-cache",
    ] {
        assert!(native.stdout.contains(word), "{word}");
    }
}

/// Starts `weavon watch` in the work folder with its output piped.
fn spawn_watch(work: &Work, args: &[&str]) -> std::process::Child {
    let mut command = Command::new(WEAVON);
    command
        .arg("watch")
        .args(args)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", work.0.join(".home"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.spawn().expect("weavon watch starts")
}

/// Waits for the end of a watch run and returns its exit code and its
/// standard error. A run that does not end in 60 seconds is stopped.
fn finish_watch(mut child: std::process::Child) -> (Option<i32>, String) {
    let started = std::time::Instant::now();
    let mut code = None;
    while started.elapsed() < std::time::Duration::from_secs(60) {
        if let Ok(Some(status)) = child.try_wait() {
            code = status.code();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if code.is_none() {
        let _ = child.kill();
    }
    let output = child.wait_with_output().expect("weavon watch ends");
    (code, String::from_utf8_lossy(&output.stderr).into_owned())
}

/// Waits until a file holds `text`.
fn wait_for_text(path: &Path, text: &str) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(30) {
        if std::fs::read_to_string(path).is_ok_and(|found| found.contains(text)) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

#[test]
fn watch_once_builds_the_output_and_reports_the_tracked_files() {
    let work = Work::new("watch-once");
    work.write("input.md", "# Title\n\n!include child.md\n");
    work.write("child.md", "Child text.\n");
    let child = spawn_watch(
        &work,
        &[
            "input.md",
            "-o",
            "out.html",
            "--once",
            "-f",
            "markdown+x_include",
        ],
    );
    let (code, stderr) = finish_watch(child);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(
        stderr.starts_with("Built out.html in ") && stderr.contains("(2 tracked files)"),
        "{stderr}"
    );
    let html = String::from_utf8(work.read("out.html")).expect("UTF-8");
    assert!(html.contains("<p>Child text.</p>"), "{html}");
    let leftovers: Vec<_> = std::fs::read_dir(&work.0)
        .expect("the folder is read")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains("weavon-watch"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    let missing = work.run(&["watch", "input.md", "--once"], "");
    assert_eq!(missing.code, 6);
    assert!(missing.stderr.contains("-o OUTPUT"), "{}", missing.stderr);
    let help = work.run(&["watch", "--help"], "");
    assert!(
        help.stdout
            .starts_with("Usage: weavon watch INPUT -o OUTPUT")
    );
}

#[test]
fn watch_rebuilds_after_a_change_of_an_included_file() {
    let work = Work::new("watch-live");
    work.write("input.md", "# Title\n\n!include child.md\n");
    work.write("child.md", "First version.\n");
    let child = spawn_watch(
        &work,
        &[
            "input.md",
            "-o",
            "out.html",
            "-f",
            "markdown+x_include",
            "--interval",
            "50",
            "--max-rebuilds",
            "1",
        ],
    );
    assert!(wait_for_text(&work.path("out.html"), "First version."));
    let input_before = work.read("input.md");
    work.write("child.md", "Second, longer version.\n");
    let (code, stderr) = finish_watch(child);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("Rebuilt out.html in "), "{stderr}");
    assert_eq!(work.read("input.md"), input_before);
    let html = String::from_utf8(work.read("out.html")).expect("UTF-8");
    assert!(html.contains("<p>Second, longer version.</p>"), "{html}");
}

#[test]
fn a_failed_watch_pass_keeps_the_last_good_output() {
    let work = Work::new("watch-error");
    work.write("input.md", "# Title\n\n!include child.md\n");
    work.write("child.md", "Good text.\n");
    let child = spawn_watch(
        &work,
        &[
            "input.md",
            "-o",
            "out.html",
            "-f",
            "markdown+x_include",
            "--interval",
            "50",
            "--max-rebuilds",
            "1",
        ],
    );
    assert!(wait_for_text(&work.path("out.html"), "Good text."));
    let good = work.read("out.html");
    work.write("input.md", "# Title\n\n!include missing.md\n");
    let (code, stderr) = finish_watch(child);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("Watch error (kept previous out.html): "),
        "{stderr}"
    );
    assert_eq!(work.read("out.html"), good);
    // `--once` gives a failure exit code and writes no output.
    let once = work.run(
        &[
            "watch",
            "input.md",
            "-o",
            "new.html",
            "--once",
            "-f",
            "markdown+x_include",
        ],
        "",
    );
    assert_eq!(once.code, 1, "{}", once.stderr);
    assert!(!work.path("new.html").exists());
}

#[test]
fn compat_mode_treats_watch_as_an_input_file() {
    let work = Work::new("watch-compat");
    for run in compat_runs(&work, &["watch"], "") {
        assert_eq!(run.code, 1);
        assert!(
            run.stderr
                .ends_with("watch: withBinaryFile: does not exist (No such file or directory)\n"),
            "{}",
            run.stderr
        );
    }
    work.write("watch", "# Watch\n");
    for run in compat_runs(&work, &["watch", "-t", "html"], "") {
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert_eq!(run.stdout, "<h1 id=\"watch\">Watch</h1>\n");
    }
    let help: Vec<Run> = compat_runs(&work, &["--help"], "");
    for run in &help {
        assert_eq!(run.code, 0);
        assert_eq!(run.stdout, help[0].stdout);
        assert!(!run.stdout.contains("watch"));
    }
    let native = work.run(&["--help-all"], "");
    let (_, pandoc_options) = help[0].stdout.split_once('\n').expect("a usage line");
    assert!(native.stdout.ends_with(pandoc_options));
    assert!(native.stdout.contains("    watch "));
}

#[cfg(feature = "server")]
#[test]
fn server_help_names_the_native_routes_only_in_native_mode() {
    const PANDOC_SERVER_HELP: &str = "Usage: pandoc [OPTION...]\n  -p NUMBER  --port=NUMBER     port number\n  -t NUMBER  --timeout=NUMBER  timeout (seconds)\n  -h         --help            help message\n  -v         --version         version info\n\n";
    let work = Work::new("server-help");
    for run in compat_runs(&work, &["server", "--help"], "") {
        assert_eq!((run.code, run.stdout.as_str()), (0, PANDOC_SERVER_HELP));
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let run = work.run_with(&["--help"], "", |command| {
            command.arg0("pandoc-server");
        });
        assert_eq!((run.code, run.stdout.as_str()), (0, PANDOC_SERVER_HELP));
    }
    let native = work.run(&["server", "--help"], "");
    assert_eq!(native.code, 0);
    assert!(
        native
            .stdout
            .starts_with("Usage: weavon server [OPTIONS]\n"),
        "{}",
        native.stdout
    );
    assert!(
        !native.stdout.contains("pandoc [OPTION"),
        "{}",
        native.stdout
    );
    for text in [
        "--host ADDR",
        "--bind",
        "127.0.0.1",
        "/healthz",
        "/metrics",
        "/v1/convert",
        "--compat=pandoc",
    ] {
        assert!(native.stdout.contains(text), "{text}");
    }
    // Compat mode keeps the Pandoc options, so `--host` is unknown there.
    for run in compat_runs(&work, &["server", "--host", "0.0.0.0"], "") {
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                6,
                "Unknown option: --host\nTry --help for more information.\n"
            )
        );
    }
}

#[cfg(feature = "server")]
#[test]
fn native_server_listens_on_loopback_unless_host_is_given() {
    use std::io::{BufRead, BufReader};

    let first_line = |args: &[&str]| {
        let mut child = Command::new(WEAVON)
            .args(args)
            .env_remove("WEAVON_COMPAT")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server starts");
        let mut line = String::new();
        let stderr = child.stderr.take().expect("stderr");
        BufReader::new(stderr)
            .read_line(&mut line)
            .expect("the server writes its address");
        let _ = child.kill();
        let _ = child.wait();
        line
    };
    let line = first_line(&["server", "--port", "0"]);
    assert!(line.starts_with("Starting server on 127.0.0.1:"), "{line}");
    let line = first_line(&["server", "--port=0", "--host", "0.0.0.0"]);
    assert!(line.starts_with("Starting server on 0.0.0.0:"), "{line}");
    let line = first_line(&["server", "--port=0", "--bind=127.0.0.1"]);
    assert!(line.starts_with("Starting server on 127.0.0.1:"), "{line}");
    let line = first_line(&["--compat=pandoc-3.14", "server", "--port=0"]);
    assert!(line.starts_with("Starting server on port "), "{line}");
}

#[test]
fn native_docx_and_pdf_flags_work_and_compat_mode_rejects_them() {
    use weavon_archive::zip::{Archive, ArchiveLimits};

    let work = Work::new("docx-pdf-flags");

    // 1. Compat mode (--compat=pandoc-<!-- fact:pandoc_version_num -->3.14<!-- /fact -->, WEAVON_COMPAT=pandoc-<!-- fact:pandoc_version_num -->3.14<!-- /fact -->, argv[0]="pandoc")
    //    must reject all 4 flags with Pandoc's exact unknown-option error (exit code 6).
    for option in [
        "--docx-live-fields",
        "--pdf-preset=article",
        "--pdf-standard=a-2u",
        "--pdf-fallback=fragment",
    ] {
        let name = option.split('=').next().unwrap_or(option);
        for run in compat_runs(&work, &[option], "") {
            assert_eq!(
                (run.code, run.stderr.as_str()),
                (
                    6,
                    format!("Unknown option {name}.\nTry pandoc --help for more information.\n")
                        .as_str()
                ),
                "{option}"
            );
        }
    }

    // 2. Native mode accepts all 4 flags and injects them into document metadata.
    let run = work.run(
        &[
            "--docx-live-fields",
            "--pdf-preset=article",
            "--pdf-standard=a-2u,ua-1",
            "--pdf-fallback=fragment",
            "-t",
            "json",
        ],
        "# Heading\n\nHello.\n",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let json: serde_json::Value = serde_json::from_str(&run.stdout).expect("valid JSON");
    assert_eq!(json["meta"]["docx-live-fields"]["t"], "MetaBool");
    assert_eq!(json["meta"]["docx-live-fields"]["c"], true);
    assert_eq!(json["meta"]["pdf-preset"]["c"], "article");
    assert_eq!(json["meta"]["pdf-standard"]["c"], "a-2u,ua-1");
    assert_eq!(json["meta"]["pdf-fallback"]["c"], "fragment");

    // 3. --docx-live-fields emits live Word Zotero citation fields in DOCX output.
    let docx_run = work.run(
        &["--docx-live-fields", "-t", "docx", "-o", "live.docx"],
        "See [@smith2020].\n",
    );
    assert_eq!(docx_run.code, 0, "{}", docx_run.stderr);
    let docx_bytes = work.read("live.docx");
    let mut docx_zip = Archive::open(&docx_bytes, ArchiveLimits::default()).expect("open docx");
    let doc_xml = String::from_utf8(
        docx_zip
            .read("word/document.xml")
            .expect("read document.xml")
            .expect("document.xml present"),
    )
    .expect("utf8");
    assert!(
        doc_xml.contains("ADDIN ZOTERO_ITEM CSL_CITATION"),
        "expected live Word citation field in DOCX: {doc_xml}"
    );

    // 4. Embedded PDF succeeds with supported PDF native flags (including --pdf-standard=none).
    let pdf_run = work.run(
        &[
            "--pdf-engine=embedded",
            "--pdf-preset=report",
            "--pdf-standard=a-2u",
            "--pdf-fallback=off",
            "-o",
            "out.pdf",
        ],
        "# Report\n\nBody text.\n",
    );
    assert_eq!(pdf_run.code, 0, "{}", pdf_run.stderr);
    assert!(work.read("out.pdf").starts_with(b"%PDF-1.7"));

    let pdf_none = work.run(
        &[
            "--pdf-engine=embedded",
            "--pdf-standard=none",
            "-o",
            "out-none.pdf",
        ],
        "# Plain PDF\n\nBody.\n",
    );
    assert_eq!(pdf_none.code, 0, "{}", pdf_none.stderr);
    assert!(work.read("out-none.pdf").starts_with(b"%PDF-1.7"));

    // 5. Invalid and unsupported values fail cleanly with exit code 6.
    for bad in [
        "--pdf-preset=tabloid",
        "--pdf-standard=bogus",
        "--pdf-standard=x-4",
        "--pdf-standard=a-1b",
        "--pdf-standard=a-4",
        "--pdf-standard=ua-2",
        "--pdf-standard=none,a-2u",
        "--pdf-fallback=always",
    ] {
        let fail = work.run(&[bad, "-t", "plain"], "hi\n");
        assert_eq!(fail.code, 6, "{bad}: {}", fail.stderr);
        if bad.starts_with("--pdf-standard=") && !bad.contains(',') {
            assert!(
                fail.stderr.contains("none, pdfa-2b, pdfa-2u, pdfua-1"),
                "{bad}: {}",
                fail.stderr
            );
        }
    }

    // 5b. Native --help-all lists all 4 flags; compat --help omits them completely.
    let native_help = work.run(&["--help-all"], "");
    assert_eq!(native_help.code, 0);
    let compat_helps = compat_runs(&work, &["--help"], "");
    for flag in [
        "--pdf-preset",
        "--pdf-standard",
        "--pdf-fallback",
        "--docx-live-fields",
    ] {
        assert!(
            native_help.stdout.contains(flag),
            "native --help missing {flag}"
        );
        for compat_help in &compat_helps {
            assert_eq!(compat_help.code, 0);
            assert!(
                !compat_help.stdout.contains(flag),
                "compat --help leaked {flag}"
            );
        }
    }

    // 5c. Untrusted document metadata `pdf-fallback` warns; CLI `--pdf-fallback` is trusted.
    let untrusted_fb = work.run(
        &[
            "--pdf-engine=embedded",
            "--diagnostics=json",
            "-o",
            "untrusted-fb.pdf",
        ],
        "---\npdf-fallback: fragment\n---\n\nHello.\n",
    );
    assert_eq!(untrusted_fb.code, 0, "{}", untrusted_fb.stderr);
    assert!(
        untrusted_fb.stderr.contains("W_PDF_FALLBACK_UNTRUSTED"),
        "expected untrusted fallback diagnostic: {}",
        untrusted_fb.stderr
    );
    let trusted_fb = work.run(
        &[
            "--pdf-engine=embedded",
            "--pdf-fallback=off",
            "--diagnostics=json",
            "-o",
            "trusted-fb.pdf",
        ],
        "---\npdf-fallback: fragment\n---\n\nHello.\n",
    );
    assert_eq!(trusted_fb.code, 0, "{}", trusted_fb.stderr);
    assert!(
        !trusted_fb.stderr.contains("W_PDF_FALLBACK_UNTRUSTED"),
        "CLI --pdf-fallback must be trusted: {}",
        trusted_fb.stderr
    );

    // 6. weavon.yaml top-level keys work without unknown-key warnings and CLI overrides them.
    work.write(
        "weavon.yaml",
        "docx-live-fields: true\npdf-preset: book\npdf-standard: a-2b\npdf-fallback: document\n",
    );
    work.write("doc.md", "Hello.\n");
    let cfg_run = work.run(&["doc.md", "-t", "json"], "");
    assert_eq!(cfg_run.code, 0, "{}", cfg_run.stderr);
    assert!(
        !cfg_run.stderr.contains("unknown key"),
        "{}",
        cfg_run.stderr
    );
    let cfg_json: serde_json::Value = serde_json::from_str(&cfg_run.stdout).expect("valid JSON");
    assert_eq!(cfg_json["meta"]["docx-live-fields"]["c"], true);
    assert_eq!(cfg_json["meta"]["pdf-preset"]["c"], "book");
    assert_eq!(cfg_json["meta"]["pdf-standard"]["c"], "a-2b");
    assert_eq!(cfg_json["meta"]["pdf-fallback"]["c"], "document");

    let override_run = work.run(&["doc.md", "--pdf-preset=slides", "-t", "json"], "");
    assert_eq!(override_run.code, 0, "{}", override_run.stderr);
    let override_json: serde_json::Value =
        serde_json::from_str(&override_run.stdout).expect("valid JSON");
    assert_eq!(override_json["meta"]["pdf-preset"]["c"], "slides");
}

#[test]
fn x_diagrams_embeds_rasterized_png_or_svg_across_docx_pptx_epub_and_latex_without_rsvg() {
    use weavon_archive::media::image_size_and_mime;
    use weavon_archive::zip::{Archive, ArchiveLimits};

    let work = Work::new("diagrams-vector-wiring");
    let source = "# Architecture\n\n```mermaid\nflowchart LR\n  A[Client] --> B[Weavon]\n```\n";

    // Run with empty PATH so neither rsvg-convert nor inkscape can ever be invoked.
    let run_no_path = |args: &[&str]| {
        work.run_with(args, source, |command| {
            command.env("PATH", "");
        })
    };

    // 1. DOCX: embeds rasterized PNG media cleanly without raw SVG.
    let docx = run_no_path(&["-f", "markdown+x_diagrams", "-t", "docx", "-o", "out.docx"]);
    assert_eq!(docx.code, 0, "{}", docx.stderr);
    let docx_bytes = work.read("out.docx");
    let mut docx_zip = Archive::open(&docx_bytes, ArchiveLimits::default()).expect("open docx");
    let docx_png = docx_zip
        .entry_names()
        .into_iter()
        .find(|name| name.starts_with("word/media/") && name.ends_with(".png"))
        .map(str::to_owned)
        .expect("DOCX should embed rasterized diagram PNG");
    assert!(
        !docx_zip
            .entry_names()
            .iter()
            .any(|name| name.ends_with(".svg")),
        "DOCX should rasterize diagram SVG to PNG"
    );
    let (dims, mime) = image_size_and_mime(
        &docx_zip
            .read(&docx_png)
            .expect("read png")
            .expect("png bytes"),
        None,
    );
    assert_eq!(mime, Some("image/png"));
    assert!(dims.is_some_and(|(w, h)| w > 0 && h > 0), "{dims:?}");

    // 2. PPTX: embeds rasterized PNG media cleanly without raw SVG.
    let pptx = run_no_path(&["-f", "markdown+x_diagrams", "-t", "pptx", "-o", "out.pptx"]);
    assert_eq!(pptx.code, 0, "{}", pptx.stderr);
    let pptx_bytes = work.read("out.pptx");
    let mut pptx_zip = Archive::open(&pptx_bytes, ArchiveLimits::default()).expect("open pptx");
    let pptx_png = pptx_zip
        .entry_names()
        .into_iter()
        .find(|name| name.starts_with("ppt/media/") && name.ends_with(".png"))
        .map(str::to_owned)
        .expect("PPTX should embed rasterized diagram PNG");
    assert!(
        !pptx_zip
            .entry_names()
            .iter()
            .any(|name| name.ends_with(".svg")),
        "PPTX should rasterize diagram SVG to PNG"
    );
    let (dims, mime) = image_size_and_mime(
        &pptx_zip
            .read(&pptx_png)
            .expect("read png")
            .expect("png bytes"),
        None,
    );
    assert_eq!(mime, Some("image/png"));
    assert!(dims.is_some_and(|(w, h)| w > 0 && h > 0), "{dims:?}");

    // 3. EPUB: bundles MediaBag SVG with image/svg+xml and properties="svg" on spine item.
    let epub = run_no_path(&["-f", "markdown+x_diagrams", "-t", "epub", "-o", "out.epub"]);
    assert_eq!(epub.code, 0, "{}", epub.stderr);
    let epub_bytes = work.read("out.epub");
    let mut epub_zip = Archive::open(&epub_bytes, ArchiveLimits::default()).expect("open epub");
    let epub_svg = epub_zip
        .entry_names()
        .into_iter()
        .find(|name| name.starts_with("EPUB/media/") && name.ends_with(".svg"))
        .map(str::to_owned)
        .expect("EPUB should embed diagram SVG");
    let svg_bytes = epub_zip
        .read(&epub_svg)
        .expect("read svg")
        .expect("svg bytes");
    assert!(svg_bytes.starts_with(b"<svg "));
    let opf = String::from_utf8(
        epub_zip
            .read("EPUB/content.opf")
            .expect("read opf")
            .expect("opf bytes"),
    )
    .expect("utf8");
    assert!(opf.contains("media-type=\"image/svg+xml\""), "{opf}");
    assert!(opf.contains("properties=\"svg\""), "{opf}");

    // 4. LaTeX: emits \includegraphics referencing rasterized companion .png (never \includesvg).
    let latex = run_no_path(&["-f", "markdown+x_diagrams", "-t", "latex"]);
    assert_eq!(latex.code, 0, "{}", latex.stderr);
    assert!(
        latex.stdout.contains("\\includegraphics[") && latex.stdout.contains(".png}"),
        "{}",
        latex.stdout
    );
    assert!(
        !latex.stdout.contains("\\includesvg") && !latex.stdout.contains("data:image/svg+xml"),
        "{}",
        latex.stdout
    );

    // 5. LaTeX with `-o out.tex` writes the companion diagram PNG next to out.tex so it does not dangle.
    let extract_png_ref = |tex: &str| -> String {
        let marker = "\\includegraphics";
        let start = tex.find(marker).expect("includegraphics in tex");
        let after = &tex[start..];
        let brace = after.find("]{").expect("]{ after includegraphics options") + 2;
        let close = after[brace..].find('}').expect("closing brace");
        after[brace..brace + close].to_owned()
    };

    let latex_file = run_no_path(&["-f", "markdown+x_diagrams", "-t", "latex", "-o", "out.tex"]);
    assert_eq!(latex_file.code, 0, "{}", latex_file.stderr);
    let tex_text = String::from_utf8(work.read("out.tex")).expect("utf8 tex");
    let png_rel = extract_png_ref(&tex_text);
    assert!(
        png_rel.starts_with("media/diagram-") && png_rel.ends_with(".png"),
        "unexpected diagram ref: {png_rel}"
    );
    let png_bytes = work.read(&png_rel);
    let (dims, mime) = image_size_and_mime(&png_bytes, None);
    assert_eq!(mime, Some("image/png"));
    assert!(dims.is_some_and(|(w, h)| w > 0 && h > 0), "{dims:?}");

    // 6. LaTeX in a subdirectory `-o nested/out.tex` writes companion PNG relative to `nested/`.
    let nested_latex = run_no_path(&[
        "-f",
        "markdown+x_diagrams",
        "-t",
        "latex",
        "-o",
        "nested/out.tex",
    ]);
    assert_eq!(nested_latex.code, 0, "{}", nested_latex.stderr);
    let nested_tex = String::from_utf8(work.read("nested/out.tex")).expect("utf8 nested tex");
    let nested_rel = extract_png_ref(&nested_tex);
    let nested_png = work.read(&format!("nested/{nested_rel}"));
    assert_eq!(image_size_and_mime(&nested_png, None).1, Some("image/png"));

    // 7. LaTeX with `--extract-media=assets -o extracted.tex` writes companion PNG under `assets/`.
    let extracted_latex = run_no_path(&[
        "-f",
        "markdown+x_diagrams",
        "-t",
        "latex",
        "--extract-media=assets",
        "-o",
        "extracted.tex",
    ]);
    assert_eq!(extracted_latex.code, 0, "{}", extracted_latex.stderr);
    let extracted_tex = String::from_utf8(work.read("extracted.tex")).expect("utf8 extracted tex");
    let extracted_rel = extract_png_ref(&extracted_tex);
    assert!(
        extracted_rel.starts_with("assets/media/diagram-") && extracted_rel.ends_with(".png"),
        "unexpected extracted ref: {extracted_rel}"
    );
    let extracted_png = work.read(&extracted_rel);
    assert_eq!(
        image_size_and_mime(&extracted_png, None).1,
        Some("image/png")
    );
}

#[test]
fn x_diagrams_renders_er_class_state_and_gantt_to_html_and_embedded_pdf() {
    let work = Work::new("expanded-mermaid");
    let md = "\
```mermaid
erDiagram
    CUSTOMER {
        int id PK
        string name
    }
    ORDER {
        int id PK
        int customer_id FK
    }
    CUSTOMER ||--o{ ORDER : places
```

```mermaid
classDiagram
    class Shape {
        <<abstract>>
        +area() double
    }
    class Circle {
        -double r
        +area() double
    }
    Shape <|-- Circle : extends
```

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Active : start
    state Active {
        [*] --> Running
        Running --> Paused : pause
    }
    Active --> [*]
```

```mermaid
gantt
    title Roadmap
    dateFormat YYYY-MM-DD
    section Core
    Parser :done, p1, 2026-01-01, 5d
    Layout :active, p2, after p1, 1w
    Ship :milestone, m1, after p2, 0d
```
";

    let html = work.run(&["-f", "markdown+x_diagrams", "-t", "html"], md);
    assert_eq!(html.code, 0, "{}", html.stderr);
    assert_eq!(
        html.stdout
            .matches("<svg xmlns=\"http://www.w3.org/2000/svg\"")
            .count(),
        4,
        "{}",
        html.stdout
    );
    for text in [
        ">CUSTOMER<",
        ">places<",
        ">Shape<",
        ">Circle<",
        ">Idle<",
        ">Running<",
        "Roadmap",
        ">Parser<",
    ] {
        assert!(html.stdout.contains(text), "{text}: {}", html.stdout);
    }

    // Embedded PDF renders all 4 SVGs as native vector graphics with zero error.
    let pdf = work.run(
        &[
            "-f",
            "markdown+x_diagrams",
            "--pdf-engine=embedded",
            "-o",
            "diagrams.pdf",
        ],
        md,
    );
    assert_eq!(pdf.code, 0, "{}", pdf.stderr);
    let pdf_bytes = work.read("diagrams.pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"), "expected PDF header");
    assert!(pdf_bytes.len() > 2000, "PDF too small: {}", pdf_bytes.len());
}

#[test]
fn x_charts_renders_inline_and_csv_charts_and_respects_sandbox_and_compat() {
    let work = Work::new("native-charts");
    work.write(
        "sales.csv",
        "Quarter,North,South\nQ1,12,8\nQ2,19,14\nQ3,25,17\n",
    );

    let md = "\
```chart
type: bar
title: Inline Bar
labels: [A, B, C]
series:
  - name: S1
    values: [10, -4, 18]
```

```chart
type: line
title: CSV Trend
source: sales.csv
```

```weavon-chart
type: scatter
title: XY Scatter
series:
  - name: Obs
    points: [[1, 2], [2.5, 4.1], [4, 3.2]]
```

```chart
type: area
title: Growth Area
labels: [Jan, Feb, Mar]
series:
  - name: Users
    values: [50, 90, 145]
```
";
    work.write("report.md", md);

    // 1. HTML output renders all 4 charts as inline SVG.
    let html = work.run(&["-f", "markdown+x_charts", "-t", "html", "report.md"], "");
    assert_eq!(html.code, 0, "{}", html.stderr);
    assert_eq!(
        html.stdout
            .matches("<svg xmlns=\"http://www.w3.org/2000/svg\"")
            .count(),
        4,
        "{}",
        html.stdout
    );
    for text in [
        "Inline Bar",
        "CSV Trend",
        ">North<",
        ">South<",
        "XY Scatter",
        "Growth Area",
    ] {
        assert!(html.stdout.contains(text), "{text}: {}", html.stdout);
    }

    // 2. Embedded PDF renders charts via media bag SVG -> vector PDF paths.
    let pdf = work.run(
        &[
            "-f",
            "markdown+x_charts",
            "--pdf-engine=embedded",
            "-o",
            "charts.pdf",
            "report.md",
        ],
        "",
    );
    assert_eq!(pdf.code, 0, "{}", pdf.stderr);
    let pdf_bytes = work.read("charts.pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"), "expected PDF header");
    assert!(pdf_bytes.len() > 2000, "PDF too small: {}", pdf_bytes.len());

    // 3. `--sandbox` blocks external `source: sales.csv` while keeping inline charts working!
    let sandboxed = work.run(
        &[
            "--sandbox",
            "-f",
            "markdown+x_charts",
            "-t",
            "html",
            "--diagnostics=json",
        ],
        md,
    );
    assert_eq!(sandboxed.code, 0, "{}", sandboxed.stderr);
    assert_eq!(
        sandboxed
            .stdout
            .matches("<svg xmlns=\"http://www.w3.org/2000/svg\"")
            .count(),
        3,
        "3 inline charts rendered, 1 external CSV chart blocked"
    );
    assert!(
        sandboxed.stdout.contains("sales.csv"),
        "blocked chart stays a code block"
    );
    assert!(
        sandboxed.stderr.contains("W_CHART_UNSUPPORTED") && sandboxed.stderr.contains("sandbox"),
        "{}",
        sandboxed.stderr
    );

    // 4. Without `+x_charts`, chart blocks stay literal code blocks.
    let plain = work.run(&["-t", "html"], md);
    assert_eq!(plain.code, 0, "{}", plain.stderr);
    assert!(!plain.stdout.contains("<svg"), "{}", plain.stdout);

    // 5. <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compat mode rejects `+x_charts` with exit code 23 and leaves blocks untouched.
    for run in compat_runs(&work, &["-f", "markdown+x_charts"], "x") {
        assert_eq!(run.code, 23);
        assert_eq!(
            run.stderr,
            "The extension 'x_charts' is not supported for markdown.\n\
             Use --list-extensions=markdown to list supported extensions.\n"
        );
    }
    for run in compat_runs(&work, &["-t", "html"], md) {
        assert_eq!(run.code, 0, "{}", run.stderr);
        assert!(!run.stdout.contains("<svg"), "{}", run.stdout);
        assert!(run.stdout.contains("Inline Bar"), "{}", run.stdout);
    }
}

#[test]
fn trusted_book_build_expands_x_charts_and_untrusted_skips_it() {
    let work = Work::new("book-charts");
    work.write("metrics.csv", "Quarter,Rev\nQ1,10\nQ2,25\nQ3,40\n");
    work.write(
        "ch1.md",
        "# Metrics\n\n\
```chart
type: bar
title: Book Inline Chart
labels: [A, B]
series:
  - name: S1
    values: [4, 9]
```

```chart
type: line
title: Book CSV Chart
source: metrics.csv
```
",
    );
    work.write(
        "weavon.yaml",
        "\
title: Chart Book
chapters:
  - ch1.md
targets:
  - format: html
    output-file: index.html
  - format: pdf
    output-file: book.pdf
",
    );

    // Trusted book build expands both inline and CSV charts in HTML and PDF.
    let trusted = work.run(
        &[
            "build",
            "--trust-config",
            "--target",
            "html,pdf",
            "--output-dir",
            "dist-trusted",
        ],
        "",
    );
    assert_eq!(trusted.code, 0, "{}", trusted.stderr);
    let html = String::from_utf8(work.read("dist-trusted/index.html")).unwrap();
    assert_eq!(
        html.matches("<svg xmlns=\"http://www.w3.org/2000/svg\"")
            .count(),
        2,
        "{html}"
    );
    assert!(html.contains("Book Inline Chart"), "{html}");
    assert!(html.contains("Book CSV Chart"), "{html}");
    assert!(html.contains(">Q1<"), "{html}");
    let pdf_bytes = work.read("dist-trusted/book.pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"));
    assert!(pdf_bytes.len() > 2000);

    // Untrusted book build refuses to build silently with skipped keys (and does not expand x_charts).
    let untrusted = work.run(
        &[
            "build",
            "--target",
            "html",
            "--output-dir",
            "dist-untrusted",
        ],
        "",
    );
    assert_ne!(untrusted.code, 0, "{}", untrusted.stderr);
    assert!(
        untrusted.stderr.contains("--trust-config"),
        "{}",
        untrusted.stderr
    );
    assert!(!work.0.join("dist-untrusted/index.html").exists());
}

/// Regression: `-t chunkedhtml -o DIR` wrote the ZIP archive to the file
/// `DIR`. <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> makes the folder `DIR` with the files, and writes a
/// ZIP archive only for an output path with the extension `.zip`.
#[test]
fn chunkedhtml_output_without_zip_extension_is_a_folder() {
    let work = Work::new("chunkedhtml-folder");
    work.write("in.md", "# A\n\ntext\n\n# B\n\nmore\n");
    for mode in ["--compat=pandoc-3.14", "--compat=native"] {
        let dir = format!("site{}", mode.len());
        let run = work.run(
            &[
                mode,
                "in.md",
                "-t",
                "chunkedhtml",
                "-o",
                &format!("out/{dir}"),
            ],
            "",
        );
        assert_eq!(run.code, 0, "{mode}: {}", run.stderr);
        for name in ["index.html", "sitemap.json", "1-a.html", "2-b.html"] {
            assert!(
                work.path(&format!("out/{dir}/{name}")).is_file(),
                "{mode}: missing {name}"
            );
        }
        // An existing path is an error, as in Pandoc, and stays unchanged.
        let again = work.run(
            &[
                mode,
                "in.md",
                "-t",
                "chunkedhtml",
                "-o",
                &format!("out/{dir}"),
            ],
            "",
        );
        assert_eq!(again.code, 1, "{mode}: {}", again.stderr);
        assert!(
            again.stderr.contains(&format!(
                "out/{dir}: createDirectory: already exists (File exists)"
            )),
            "{mode}: {}",
            again.stderr
        );
        assert!(!work.read(&format!("out/{dir}/2-b.html")).is_empty());
    }
    let run = work.run(&["in.md", "-t", "chunkedhtml", "-o", "site.ZIP"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(work.read("site.ZIP").starts_with(b"PK\x03\x04"));
}

/// Regression: the CriticMarkup diff of a table had no separator row, so a
/// Markdown reader read the rows as text.
#[test]
fn diff_of_a_table_is_a_pipe_table() {
    let work = Work::new("diff-table");
    work.write("old.md", "| H |\n|---|\n| old |\n");
    work.write("new.md", "| H |\n|---|\n| new |\n");
    let run = work.run(&["diff", "old.md", "new.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stdout, "| H |\n|---|\n| {~~old~>new~~} |\n");
    let native = work.run(&["-f", "markdown", "-t", "native"], &run.stdout);
    assert!(native.stdout.starts_with("[ Table"), "{}", native.stdout);
}

/// Regression: `weavon chunk` took `--max-tokens=0` and an overlap that is
/// not smaller than the chunk.
#[test]
fn chunk_rejects_a_zero_limit_and_a_large_overlap() {
    let work = Work::new("chunk-options");
    for args in [
        &["chunk", "--max-tokens=0"][..],
        &["chunk", "--max-tokens=10", "--overlap=10"],
        &["chunk", "--max-tokens=10", "--overlap=20"],
    ] {
        let run = work.run(args, "Some text.\n");
        assert_eq!(run.code, 6, "{args:?}: {}", run.stderr);
        assert!(run.stdout.is_empty(), "{args:?}: {}", run.stdout);
        assert!(
            run.stderr.contains("weavon chunk: --"),
            "{args:?}: {}",
            run.stderr
        );
    }
    for args in [
        &["chunk", "--max-tokens=10", "--overlap=4"][..],
        // The default overlap (64) does not make a small limit an error.
        &["chunk", "--max-tokens=10"],
    ] {
        let run = work.run(args, "Some text.\n");
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
    }
}

#[test]
fn an_untrusted_project_file_cannot_add_raw_head_or_body_text() {
    let work = Work::new("trust-raw-template");
    work.write("head.html", "<meta name=\"from-head-file\">\n");
    work.write(
        "weavon.yaml",
        "to: html\nstandalone: true\ninclude-in-header: head.html\n\
         variables:\n  header-includes: \"<script>alert(1)</script>\"\n  include-after: \"<script>after</script>\"\n\
         metadata:\n  include-before: \"<script>before</script>\"\n  lang: en\n",
    );
    work.write("doc.md", "# Hi\n");
    let run = work.run(&["doc.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(!run.stdout.contains("<script>"), "{}", run.stdout);
    assert!(!run.stdout.contains("from-head-file"), "{}", run.stdout);
    assert!(run.stdout.contains("lang=\"en\""), "{}", run.stdout);
    // A metadata value is text, so the writer escapes it.
    assert!(
        run.stdout.contains("&lt;script&gt;before&lt;/script&gt;"),
        "{}",
        run.stdout
    );
    for key in [
        "include-in-header",
        "variables.header-includes",
        "variables.include-after",
    ] {
        let warning = format!("weavon.yaml: '{key}' needs --trust-config and was skipped");
        assert!(run.stderr.contains(&warning), "{}", run.stderr);
    }
    let run = work.run(&["doc.md", "--trust-config"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    for text in [
        "<script>alert(1)</script>",
        "<script>after</script>",
        "from-head-file",
    ] {
        assert!(run.stdout.contains(text), "{text}: {}", run.stdout);
    }
}

#[test]
fn project_file_toc_numbering_and_pdf_engine_reach_the_conversion() {
    let work = Work::new("config-wiring");
    work.write(
        "weavon.yaml",
        "to: html\nstandalone: true\ntoc: true\nnumber-sections: true\n\
         profiles:\n  pdf:\n    to: pdf\n    pdf-engine: embedded\n  tex:\n    pdf-engine: lualatex\n",
    );
    work.write("doc.md", "# One\n\n## Two\n\nText.\n");
    let run = work.run(&["doc.md"], "");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("id=\"TOC\""), "{}", run.stdout);
    assert!(
        run.stdout.contains("class=\"header-section-number\""),
        "{}",
        run.stdout
    );
    let print = work.run(&["doc.md", "--profile", "pdf", "--print-config"], "");
    assert_eq!(print.code, 0, "{}", print.stderr);
    for text in [
        "toc: true  # ",
        "number-sections: true  # ",
        "pdf-engine: embedded  # profile pdf in ",
    ] {
        assert!(print.stdout.contains(text), "{text}: {}", print.stdout);
    }
    let print = work.run(&["doc.md", "--toc=false", "--print-config"], "");
    assert!(
        print.stdout.contains("toc: false  # command line"),
        "{}",
        print.stdout
    );
    // The starter `pdf` profile makes a PDF with no TeX and no trust.
    let output = run_without_path(&work, &["doc.md", "--profile", "pdf", "-o", "doc.pdf"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_pdf(&work.read("doc.pdf"));
    // Another engine runs a program, so it needs --trust-config.
    let run = work.run(&["doc.md", "--profile", "tex", "--print-config"], "");
    assert!(!run.stdout.contains("pdf-engine"), "{}", run.stdout);
    assert!(
        run.stderr
            .contains("weavon.yaml: 'pdf-engine' needs --trust-config and was skipped"),
        "{}",
        run.stderr
    );
    let run = work.run(
        &[
            "doc.md",
            "--profile",
            "tex",
            "--print-config",
            "--trust-config",
        ],
        "",
    );
    assert!(
        run.stdout.contains("pdf-engine: lualatex  # "),
        "{}",
        run.stdout
    );
}

#[test]
fn a_missing_pdflatex_gets_the_embedded_engine_hint_only_in_native_mode() {
    let work = Work::new("pdflatex-hint");
    work.write("doc.md", "# Hi\n");
    const PANDOC: &str =
        "'pdflatex' not found. Please select a different --pdf-engine or install 'pdflatex'\n";
    // Native mode defaults to embedded PDF; explicit `--pdf-engine=pdflatex` gets the hint.
    let native_default = run_without_path(&work, &["doc.md", "-o", "doc_embedded.pdf"]);
    assert_eq!(native_default.status.code(), Some(0));
    let native = run_without_path(&work, &["doc.md", "-o", "doc.pdf", "--pdf-engine=pdflatex"]);
    assert_eq!(native.status.code(), Some(47));
    assert_eq!(
        String::from_utf8_lossy(&native.stderr),
        format!(
            "{PANDOC}Use --pdf-engine=embedded to make the PDF with the built-in engine, which needs no TeX.\n"
        )
    );
    let compat = run_without_path(&work, &["--compat=pandoc-3.14", "doc.md", "-o", "doc.pdf"]);
    assert_eq!(compat.status.code(), Some(47));
    assert_eq!(String::from_utf8_lossy(&compat.stderr), PANDOC);
}

#[test]
fn machine_diagnostics_keep_standard_error_one_document() {
    let work = Work::new("machine-diagnostics");
    let json = |run: &Run| -> serde_json::Value {
        serde_json::from_str(&run.stderr)
            .unwrap_or_else(|error| unreachable!("{error}: {:?}", run.stderr))
    };
    // A fatal YAML error, a missing file and a bad option are one JSON array.
    let run = work.run(&["--diagnostics=json", "-t", "html"], "---\nx: [\n---");
    assert_ne!(run.code, 0);
    let value = json(&run);
    assert_eq!(value[0]["severity"], "error", "{value}");
    assert!(
        value[0]["message"]
            .as_str()
            .is_some_and(|text| text.contains("YAML")),
        "{value}"
    );
    let run = work.run(&["--diagnostics=json", "missing.md", "-t", "html"], "");
    assert_eq!(run.code, 1);
    assert_eq!(json(&run)[0]["code"], "E_IO");
    let run = work.run(&["--diagnostics", "json", "--nosuch"], "");
    assert_eq!(run.code, 6);
    assert_eq!(json(&run)[0]["code"], "E_OPTION");
    // A warning of the log goes into the array, not before it as text.
    let run = work.run(
        &["--diagnostics=json", "-t", "html"],
        "[x]: a\n[x]: b\n\n[x]\n",
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(!run.stderr.contains("[WARNING]"), "{}", run.stderr);
    let value = json(&run);
    assert_eq!(value[0]["code"], "W_DUPLICATE_LINK_REFERENCE", "{value}");
    // `--fail-if-warnings` adds its error to the same array.
    let run = work.run(
        &["--diagnostics=json", "--fail-if-warnings", "-t", "html"],
        "[x]: a\n[x]: b\n\n[x]\n",
    );
    assert_ne!(run.code, 0);
    let value = json(&run);
    assert_eq!(value[0]["code"], "W_DUPLICATE_LINK_REFERENCE", "{value}");
    assert_eq!(value[1]["code"], "E_FAIL_ON_WARNING", "{value}");
    // SARIF holds the fatal error as one result of one log.
    let run = work.run(&["--diagnostics=sarif", "-f", "bogus"], "x");
    assert_eq!(run.code, 21);
    let value = json(&run);
    assert_eq!(value["version"], "2.1.0");
    let results = &value["runs"][0]["results"];
    assert_eq!(results[0]["ruleId"], "E_UNKNOWN_READER", "{value}");
    assert_eq!(results[0]["level"], "error");
    // Human diagnostics keep the text form.
    let run = work.run(&["-t", "html"], "[x]: a\n[x]: b\n\n[x]\n");
    assert_eq!(
        run.stderr,
        "[WARNING] Duplicate link reference '[x]' at line 2 column 1\n"
    );
}

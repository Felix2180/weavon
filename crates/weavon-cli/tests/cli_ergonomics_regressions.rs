//! Regression tests covering CLI ergonomics, `init`, `build`, `preview`,
//! `merge`, embedded PDF `--css`, and setup/doctor/completions/git-setup/diff fixes.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed program start or file read stops the test"
)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

// Minimal valid 1x1 red PNG.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

struct Work(PathBuf);

impl Work {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("weavon-ergo-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.path(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(full, text).expect("write text");
    }

    fn write_bytes(&self, rel: &str, bytes: &[u8]) {
        let full = self.path(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(full, bytes).expect("write bytes");
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct RunOutput {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_in(dir: &Path, args: &[&str]) -> RunOutput {
    run_in_with(dir, args, None, |_| {})
}

fn run_in_with(
    dir: &Path,
    args: &[&str],
    stdin_data: Option<&[u8]>,
    configure: impl FnOnce(&mut Command),
) -> RunOutput {
    let mut cmd = Command::new(WEAVON);
    cmd.current_dir(dir)
        .args(args)
        .env_remove("WEAVON_COMPAT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    configure(&mut cmd);
    let mut child = cmd.spawn().expect("spawn weavon");
    if let Some(bytes) = stdin_data {
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(bytes)
            .expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait weavon");
    RunOutput {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[test]
fn init_and_parent_config_do_not_hijack_explicit_output_extensions() {
    let work = Work::new("init-output-ext");
    let init = run_in(&work.0, &["init"]);
    assert_eq!(init.code, 0, "{}", init.stderr);
    let starter = fs::read_to_string(work.path("weavon.yaml")).expect("read starter");
    assert!(
        !starter.lines().any(|l| l.starts_with("to:")),
        "starter weavon.yaml must not set top-level to: {starter}"
    );

    let sub = work.path("nested/sub");
    fs::create_dir_all(&sub).expect("mkdir sub");
    work.write("nested/sub/notes.md", "# Title\n\nHello **world**.\n");

    for (out, magic) in [
        ("notes.docx", &b"PK\x03\x04"[..]),
        ("notes.epub", &b"PK\x03\x04"[..]),
        ("notes.odt", &b"PK\x03\x04"[..]),
        ("notes.pdf", &b"%PDF-"[..]),
    ] {
        let res = run_in(&sub, &["notes.md", "-o", out]);
        assert_eq!(res.code, 0, "{out}: {}", res.stderr);
        let bytes = fs::read(sub.join(out)).expect("read output");
        assert!(
            bytes.starts_with(magic),
            "{out} did not start with expected magic bytes: {:?}",
            &bytes[..bytes.len().min(16)]
        );
    }
    let tex = run_in(&sub, &["notes.md", "-o", "notes.tex"]);
    assert_eq!(tex.code, 0, "{}", tex.stderr);
    let tex_text = fs::read_to_string(sub.join("notes.tex")).expect("read tex");
    assert!(
        tex_text.contains("\\section") && !tex_text.contains("<h1"),
        "expected LaTeX output, got: {tex_text}"
    );

    // Even when a weavon.yaml explicitly sets `to: html`, `-o notes.docx` must win,
    // while stdout (no `-o`) still respects `to: html`.
    work.write("explicit/weavon.yaml", "to: html\n");
    work.write("explicit/doc.md", "# Explicit\n\nBody.\n");
    let explicit_dir = work.path("explicit");
    let docx = run_in(&explicit_dir, &["doc.md", "-o", "doc.docx"]);
    assert_eq!(docx.code, 0, "{}", docx.stderr);
    assert!(
        fs::read(explicit_dir.join("doc.docx"))
            .unwrap()
            .starts_with(b"PK\x03\x04")
    );
    let stdout_html = run_in(&explicit_dir, &["doc.md"]);
    assert_eq!(stdout_html.code, 0, "{}", stdout_html.stderr);
    assert!(stdout_html.stdout.contains("<h1"), "{}", stdout_html.stdout);

    // A parent multi-target book weavon.yaml must not hijack or emit trust warnings
    // on unrelated one-off conversions in a child folder.
    work.write(
        "bookparent/weavon.yaml",
        "\
title: Parent Book
from: markdown+x_include
bibliography: refs.bib
chapters: [ch1.md]
targets:
  html: {}
",
    );
    work.write("bookparent/sub/oneoff.md", "# One-off\n\nText.\n");
    let oneoff = run_in(
        &work.path("bookparent/sub"),
        &["oneoff.md", "-o", "oneoff.docx"],
    );
    assert_eq!(oneoff.code, 0, "{}", oneoff.stderr);
    assert!(
        !oneoff.stderr.contains("--trust-config"),
        "parent book weavon.yaml must not spam trust warnings: {}",
        oneoff.stderr
    );
    assert!(
        fs::read(work.path("bookparent/sub/oneoff.docx"))
            .unwrap()
            .starts_with(b"PK\x03\x04")
    );
}

#[test]
fn starter_templates_are_clean_consistent_and_fail_honestly_when_untrusted() {
    let work = Work::new("starter-templates");

    // Resume: builds without --trust-config and renders "Jordan Taylor" once.
    let resume_dir = work.path("resume");
    assert_eq!(
        run_in(
            &work.0,
            &[
                "init",
                "--template",
                "resume",
                "--dir",
                resume_dir.to_str().unwrap()
            ]
        )
        .code,
        0
    );
    let resume_build = run_in(&resume_dir, &["build"]);
    assert_eq!(resume_build.code, 0, "{}", resume_build.stderr);
    let resume_text = run_in(
        &resume_dir,
        &["-s", "-f", "pdf", "-t", "plain", "dist/resume.pdf"],
    );
    assert_eq!(resume_text.code, 0, "{}", resume_text.stderr);
    assert_eq!(
        resume_text.stdout.matches("Jordan Taylor").count(),
        1,
        "resume should show name once:\n{}",
        resume_text.stdout
    );

    // Report: builds cleanly without --trust-config.
    let report_dir = work.path("report");
    assert_eq!(
        run_in(
            &work.0,
            &[
                "init",
                "--template",
                "report",
                "--dir",
                report_dir.to_str().unwrap()
            ]
        )
        .code,
        0
    );
    let report_build = run_in(&report_dir, &["build"]);
    assert_eq!(report_build.code, 0, "{}", report_build.stderr);

    // Invoice: untrusted build fails non-zero with --trust-config hint;
    // trusted build shows no duplicate title/sender and reflects edited CSV total.
    let invoice_dir = work.path("invoice");
    assert_eq!(
        run_in(
            &work.0,
            &[
                "init",
                "--template",
                "invoice",
                "--dir",
                invoice_dir.to_str().unwrap()
            ]
        )
        .code,
        0
    );
    let untrusted_invoice = run_in(&invoice_dir, &["build"]);
    assert_ne!(
        untrusted_invoice.code, 0,
        "untrusted invoice build must not exit 0 with empty table"
    );
    assert!(
        untrusted_invoice.stderr.contains("--trust-config"),
        "{}",
        untrusted_invoice.stderr
    );
    let trusted_invoice = run_in(&invoice_dir, &["build", "--trust-config"]);
    assert_eq!(trusted_invoice.code, 0, "{}", trusted_invoice.stderr);
    let inv_text = run_in(
        &invoice_dir,
        &["-s", "-f", "pdf", "-t", "plain", "dist/invoice.pdf"],
    );
    assert_eq!(inv_text.code, 0, "{}", inv_text.stderr);
    assert_eq!(
        inv_text.stdout.matches("Northwind Studio LLC").count(),
        1,
        "{}",
        inv_text.stdout
    );
    assert!(
        !inv_text.stdout.contains("$6,150.00"),
        "stale hardcoded summary total must not exist:\n{}",
        inv_text.stdout
    );
    // Editing items.csv changes the rendered total cleanly with zero stale discrepancy.
    fs::write(
        invoice_dir.join("items.csv"),
        "Item,Hours,Rate,Amount\nConsulting,10,$200,$2000\nTotal Due,10,-,$2000\n",
    )
    .unwrap();
    let rebuilt = run_in(&invoice_dir, &["build", "--trust-config", "--no-cache"]);
    assert_eq!(rebuilt.code, 0, "{}", rebuilt.stderr);
    let inv_text2 = run_in(
        &invoice_dir,
        &["-s", "-f", "pdf", "-t", "plain", "dist/invoice.pdf"],
    );
    assert!(inv_text2.stdout.contains("$2000"), "{}", inv_text2.stdout);
    assert!(!inv_text2.stdout.contains("$6150"), "{}", inv_text2.stdout);

    // Slides: single title slide (no duplicate consecutive "Quarterly Architecture Review").
    let slides_dir = work.path("slides");
    assert_eq!(
        run_in(
            &work.0,
            &[
                "init",
                "--template",
                "slides",
                "--dir",
                slides_dir.to_str().unwrap()
            ]
        )
        .code,
        0
    );
    let slides_build = run_in(&slides_dir, &["build", "--trust-config"]);
    assert_eq!(slides_build.code, 0, "{}", slides_build.stderr);
    let slides_text = run_in(
        &slides_dir,
        &["-s", "-f", "pdf", "-t", "plain", "dist/slides.pdf"],
    );
    assert_eq!(
        slides_text
            .stdout
            .matches("Quarterly Architecture Review")
            .count(),
        1,
        "{}",
        slides_text.stdout
    );
}

#[test]
fn main_cli_css_flag_wires_into_embedded_pdf_and_pdf_standard_aliases_work() {
    let work = Work::new("pdf-css-and-standards");
    work.write("doc.md", "# Styled\n\nParagraph text.\n");
    work.write("page.css", "@page { size: 400pt 600pt; margin: 72pt; }\n");
    work.write("extra.css", "h1 { color: #112233; }\n");

    let styled = run_in(
        &work.0,
        &[
            "doc.md",
            "-c",
            "page.css",
            "--css",
            "extra.css",
            "-o",
            "styled.pdf",
        ],
    );
    assert_eq!(styled.code, 0, "{}", styled.stderr);
    let raw_styled = fs::read(work.path("styled.pdf")).expect("read styled.pdf");
    let raw_text = String::from_utf8_lossy(&raw_styled);
    assert!(
        raw_text.contains("/MediaBox [0 0 400 600]"),
        "expected CSS @page size 400x600 in MediaBox"
    );

    // Sandbox allows explicit CLI --css, while still working offline/sandboxed.
    let sandboxed = run_in(
        &work.0,
        &["--sandbox", "doc.md", "--css", "page.css", "-o", "sb.pdf"],
    );
    assert_eq!(sandboxed.code, 0, "{}", sandboxed.stderr);
    assert!(
        String::from_utf8_lossy(&fs::read(work.path("sb.pdf")).unwrap())
            .contains("/MediaBox [0 0 400 600]")
    );

    // Both short (a-2u, a-2b, ua-1) and prefixed (pdfa-2u, pdfa-2b, pdfua-1) forms work.
    let pdfa2b = run_in(
        &work.0,
        &["doc.md", "--pdf-standard=pdfa-2b", "-o", "std-pdfa2b.pdf"],
    );
    assert_eq!(pdfa2b.code, 0, "pdfa-2b: {}", pdfa2b.stderr);

    for (std_flag, check_flag) in [
        ("pdfa-2u", "a-2u"),
        ("a-2u", "pdfa-2u"),
        ("a-2u", "pdfa-2b"),
        ("a-2u", "a-2b"),
        ("pdfua-1", "ua-1"),
        ("ua-1", "pdfua-1"),
        ("pdfa-2u,pdfua-1", "all"),
    ] {
        let out_name = format!(
            "std-{}-{}.pdf",
            std_flag.replace(',', "_"),
            check_flag.replace(',', "_")
        );
        let res = run_in(
            &work.0,
            &[
                "doc.md",
                &format!("--pdf-standard={std_flag}"),
                &format!("--pdf-check={check_flag}"),
                "-o",
                &out_name,
            ],
        );
        assert_eq!(
            res.code, 0,
            "standard={std_flag} check={check_flag}: {}",
            res.stderr
        );
    }

    // --help, --help-all, and `help convert` document --css and -V pdf-css.
    for args in [
        &["--help"][..],
        &["--help-all"][..],
        &["help", "convert"][..],
    ] {
        let h = run_in(&work.0, args);
        assert_eq!(h.code, 0, "{}", h.stderr);
        assert!(h.stdout.contains("--css"), "{args:?}:\n{}", h.stdout);
        assert!(h.stdout.contains("pdf-css"), "{args:?}:\n{}", h.stdout);
    }
}

#[test]
fn build_book_flags_relative_images_link_rewriting_clean_flags_and_no_self_collision() {
    let work = Work::new("build-ergonomics");

    // 1. Book build accepts --toc=false, -M, -V, --css, --number-sections=false without --target all.
    work.write(
        "book/weavon.yaml",
        "\
title: Test Book
toc: true
number-sections: true
chapters: [sub/ch1.md, sub/ch2.md]
targets:
  html: {}
",
    );
    work.write_bytes("book/sub/pic.png", TINY_PNG);
    work.write("book/extra.css", "body { background: #fafafa; }\n");
    work.write(
        "book/sub/ch1.md",
        "# Chapter One\n\n![Pic](pic.png)\n\nSee [next](ch2.md).\n",
    );
    work.write("book/sub/ch2.md", "# Chapter Two\n\nDone.\n");

    let book_dir = work.path("book");
    work.write("book/dist/index.html", "OLD_STALE_OUTPUT");
    let res = run_in(
        &book_dir,
        &[
            "build",
            "--trust-config",
            "--toc=false",
            "--number-sections=false",
            "-M",
            "subtitle=Overridden",
            "-V",
            "custom=1",
            "--css",
            "extra.css",
            "--clean-output",
        ],
    );
    assert_eq!(res.code, 0, "{}", res.stderr);
    let html = fs::read_to_string(book_dir.join("dist/index.html")).expect("book html");
    assert!(
        !html.contains("OLD_STALE_OUTPUT"),
        "--clean-output should replace prior output files"
    );
    assert!(
        !html.contains("<nav id=\"book-toc\""),
        "--toc=false must suppress book TOC"
    );
    assert!(
        html.contains("#fafafa"),
        "CLI --css must apply to book HTML"
    );
    assert!(
        book_dir.join("dist/sub/pic.png").is_file(),
        "book HTML build must copy referenced local images into output dir"
    );
    assert!(
        !html.contains("href=\"ch2.md\"") && html.contains("href=\"#chapter-two\""),
        "book HTML build must rewrite local chapter .md links to anchors: {html}"
    );

    // 2. Folder build resolves relative images against each input file's directory,
    //    copies assets into output dir, rewrites local .md links to .html, and
    //    supports --clean-markup without deleting output files.
    work.write_bytes("docs/nested/logo.png", TINY_PNG);
    work.write(
        "docs/nested/index.md",
        "# Index\n\n![Logo](logo.png)\n\nRead [Guide](guide.md#intro).\n",
    );
    work.write("docs/nested/guide.md", "# Guide\n\nHello.\n");
    let folder_res = run_in(
        &work.0,
        &["build", "docs", "--output-dir", "site", "-t", "html"],
    );
    assert_eq!(folder_res.code, 0, "{}", folder_res.stderr);
    assert!(
        work.path("site/nested/logo.png").is_file(),
        "folder build must copy relative image from input file dir into output dir"
    );
    let index_html = fs::read_to_string(work.path("site/nested/index.html")).expect("index.html");
    assert!(
        index_html.contains("href=\"guide.html#intro\""),
        "folder build must rewrite local .md links to .html: {index_html}"
    );

    let clean_markup_res = run_in(
        &work.0,
        &[
            "build",
            "docs",
            "--output-dir",
            "llm-out",
            "-t",
            "llm-markdown",
            "--clean-markup",
        ],
    );
    assert_eq!(clean_markup_res.code, 0, "{}", clean_markup_res.stderr);
    assert!(work.path("llm-out/nested/index.md").is_file());

    // 3. Running `weavon build . --output-dir .` twice skips generated HTML outputs cleanly.
    work.write("inplace/note.md", "# Inplace\n\nBody.\n");
    let inplace_dir = work.path("inplace");
    let pass1 = run_in(&inplace_dir, &["build", ".", "--output-dir", "."]);
    assert_eq!(pass1.code, 0, "{}", pass1.stderr);
    assert!(inplace_dir.join("note.html").is_file());
    let pass2 = run_in(&inplace_dir, &["build", ".", "--output-dir", "."]);
    assert_eq!(
        pass2.code, 0,
        "second `weavon build .` must skip generated output files: {}",
        pass2.stderr
    );
}

#[test]
fn preview_serves_local_images_blocks_traversal_and_escapes_and_injects_css() {
    let work = Work::new("preview-assets");
    work.write("outside_secret.txt", "TOP_SECRET_VALUE\n");
    work.write_bytes("site/dot.png", TINY_PNG);
    work.write("site/doc.md", "# Live Doc\n\n![Dot](dot.png)\n");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            work.path("outside_secret.txt"),
            work.path("site/escape.txt"),
        )
        .expect("create escape symlink");
    }

    let mut child = Command::new(WEAVON)
        .current_dir(work.path("site"))
        .args(["preview", "doc.md", "--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn preview");

    let stderr = child.stderr.take().expect("stderr");
    let mut reader = BufReader::new(stderr);
    let mut url = String::new();
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        if let Some(found) = line
            .split_whitespace()
            .find(|tok| tok.starts_with("http://"))
        {
            url = found.trim_end_matches('/').to_owned();
            break;
        }
        line.clear();
    }
    assert!(!url.is_empty(), "preview did not print URL");
    let addr = url.strip_prefix("http://").expect("http://");

    let http_get = |path: &str| -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).expect("connect preview");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");
        let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).expect("send req");
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).expect("read resp");
        let split = buf
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("http header split");
        let header = String::from_utf8_lossy(&buf[..split]).into_owned();
        let status = header
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        (status, header, buf[split + 4..].to_vec())
    };

    // 1. Local image served with 200 and image/png.
    let (status, headers, body) = http_get("/dot.png");
    assert_eq!(status, 200, "{headers}");
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("content-type: image/png"),
        "{headers}"
    );
    assert_eq!(body, TINY_PNG);

    // 2. Traversal and symlink escape blocked with 403.
    for blocked in ["/../outside_secret.txt", "/%2e%2e/outside_secret.txt"] {
        let (st, _, b) = http_get(blocked);
        assert_eq!(st, 403, "{blocked} should be 403");
        assert!(!String::from_utf8_lossy(&b).contains("TOP_SECRET_VALUE"));
    }
    #[cfg(unix)]
    {
        let (st, _, b) = http_get("/escape.txt");
        assert_eq!(st, 403, "symlink escape should be 403");
        assert!(!String::from_utf8_lossy(&b).contains("TOP_SECRET_VALUE"));
    }

    // 3. /content has img-src 'self' data: CSP, readable default CSS, and data-source-line.
    let (cst, cheaders, cbody) = http_get("/content");
    assert_eq!(cst, 200, "{cheaders}");
    assert!(
        cheaders.contains("img-src 'self' data:"),
        "CSP must allow self images: {cheaders}"
    );
    let ctext = String::from_utf8_lossy(&cbody);
    assert!(ctext.contains("<style>"), "default CSS missing: {ctext}");
    assert!(
        ctext.contains("data-source-line"),
        "source-line attributes missing: {ctext}"
    );

    // 4. Shell HTML uses WebSocket with EventSource fallback only (no duplicate subscriptions).
    let (sst, _, sbody) = http_get("/");
    assert_eq!(sst, 200);
    let stext = String::from_utf8_lossy(&sbody);
    assert!(
        stext.contains("const startSse=") && stext.contains("ws.onerror=()=>{if(!opened)"),
        "preview shell should isolate EventSource as WebSocket fallback: {stext}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn merge_ergonomics_dry_run_standalone_strict_dotfile_conflict_and_keep_going() {
    let work = Work::new("merge-ergo");
    work.write("tpl.md", "# Hi {{name}}\n\nMissing: {{ghost}}\n");
    work.write("data.csv", "id,name\n1,Alice\n");

    // 1. --dry-run validates --from eagerly.
    let bad_from = run_in(
        &work.0,
        &[
            "merge",
            "tpl.md",
            "--data",
            "data.csv",
            "--from",
            "no-such-reader",
            "--output-dir",
            "out1",
            "--dry-run",
        ],
    );
    assert_ne!(bad_from.code, 0, "dry-run must reject unknown --from");

    // 2. HTML omits standalone wrapper without -s, includes weavon generator with -s,
    //    and warns on undefined placeholders by default.
    let frag = run_in(
        &work.0,
        &[
            "merge",
            "tpl.md",
            "--data",
            "data.csv",
            "--output-dir",
            "out-frag",
            "--filename",
            "{{id}}.html",
        ],
    );
    assert_eq!(frag.code, 0, "{}", frag.stderr);
    assert!(
        frag.stderr.contains("undefined placeholder") && frag.stderr.contains("ghost"),
        "{}",
        frag.stderr
    );
    let frag_html = fs::read_to_string(work.path("out-frag/1.html")).unwrap();
    assert!(!frag_html.contains("<!DOCTYPE html>"), "{frag_html}");

    let standalone = run_in(
        &work.0,
        &[
            "merge",
            "tpl.md",
            "--data",
            "data.csv",
            "--output-dir",
            "out-sa",
            "--filename",
            "{{id}}.html",
            "-s",
        ],
    );
    assert_eq!(standalone.code, 0, "{}", standalone.stderr);
    let sa_html = fs::read_to_string(work.path("out-sa/1.html")).unwrap();
    assert!(
        sa_html.contains(&format!("content=\"weavon {}\"", weavon::WEAVON_VERSION)),
        "{sa_html}"
    );

    // 3. --strict fails on undefined placeholders (including in --dry-run).
    let strict = run_in(
        &work.0,
        &[
            "merge",
            "tpl.md",
            "--data",
            "data.csv",
            "--output-dir",
            "out-strict",
            "--filename",
            "{{id}}.html",
            "--strict",
            "--dry-run",
        ],
    );
    assert_ne!(strict.code, 0, "strict must fail on undefined placeholder");
    assert!(strict.stderr.contains("ghost"), "{}", strict.stderr);

    // 4. Rejects empty-stem dotfile filenames like `.pdf`, and --keep-going continues valid rows.
    work.write("clean.md", "# Hello {{name}}\n");
    work.write("rows.csv", "id,name\n,EmptyId\n2,Bob\n");
    let dotfile = run_in(
        &work.0,
        &[
            "merge",
            "clean.md",
            "--data",
            "rows.csv",
            "--output-dir",
            "out-dot",
            "--filename",
            "{{id}}.pdf",
        ],
    );
    assert_ne!(dotfile.code, 0, "empty-stem .pdf filename must be rejected");
    assert!(!work.path("out-dot/.pdf").exists());

    let keep_going = run_in(
        &work.0,
        &[
            "merge",
            "clean.md",
            "--data",
            "rows.csv",
            "--output-dir",
            "out-kg",
            "--filename",
            "{{id}}.pdf",
            "--keep-going",
        ],
    );
    assert_ne!(keep_going.code, 0);
    assert!(
        work.path("out-kg/2.pdf").is_file(),
        "--keep-going must still render valid rows"
    );

    // 5. Warns when explicit -t conflicts with filename extension.
    let conflict = run_in(
        &work.0,
        &[
            "merge",
            "clean.md",
            "--data",
            "data.csv",
            "--output-dir",
            "out-conflict",
            "--filename",
            "{{id}}.html",
            "-t",
            "pdf",
        ],
    );
    assert_eq!(conflict.code, 0, "{}", conflict.stderr);
    assert!(
        conflict
            .stderr
            .contains("conflicts with filename extension"),
        "{}",
        conflict.stderr
    );
}

#[test]
fn cli_polish_math_svg_sniffing_broken_pipe_diagnostics_completions_doctor_setup_git_diff() {
    let work = Work::new("cli-polish");

    // 1. --math-method=svg works in native mode and error lists svg.
    let math = run_in_with(
        &work.0,
        &["-f", "markdown", "-t", "html", "--math-method=svg"],
        Some(b"$x^2 + 1$\n"),
        |_| {},
    );
    assert_eq!(math.code, 0, "{}", math.stderr);
    assert!(math.stdout.contains("<svg"), "{}", math.stdout);

    let bad_math = run_in_with(
        &work.0,
        &["-f", "markdown", "-t", "html", "--math-method=bogus"],
        Some(b"hi\n"),
        |_| {},
    );
    assert_ne!(bad_math.code, 0);
    assert!(bad_math.stderr.contains("svg"), "{}", bad_math.stderr);

    // 2. Extensionless file content-sniffing in native mode without warning.
    work.write("noext_html", "<h1>Sniffed Title</h1><p>Body.</p>\n");
    let sniff = run_in(&work.0, &["noext_html", "-t", "plain"]);
    assert_eq!(sniff.code, 0, "{}", sniff.stderr);
    assert!(sniff.stdout.contains("Sniffed Title"), "{}", sniff.stdout);
    assert!(
        !sniff.stderr.contains("Could not deduce format"),
        "{}",
        sniff.stderr
    );

    // 3. BrokenPipe exits 0 silently.
    #[cfg(unix)]
    {
        let big = "# Heading\n\n".repeat(4000);
        work.write("big.md", &big);
        let mut child = Command::new(WEAVON)
            .current_dir(&work.0)
            .args(["big.md", "-t", "html"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn weavon for broken pipe");
        let mut out = child.stdout.take().unwrap();
        let mut one = [0u8; 16];
        let _ = out.read(&mut one);
        drop(out);
        let output = child.wait_with_output().expect("wait");
        assert!(
            output.status.success(),
            "BrokenPipe should exit 0, stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "BrokenPipe should be silent: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // 4. `pandoc --compat=native --version` prints `weavon ...`.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let ver = run_in_with(&work.0, &["--compat=native", "--version"], None, |cmd| {
            cmd.arg0("pandoc");
        });
        assert_eq!(ver.code, 0, "{}", ver.stderr);
        assert!(ver.stdout.starts_with("weavon "), "{}", ver.stdout);
    }

    // 5. `--diagnostics=json -t htlm` populates structured `"suggestion": "html"` and `"help"`.
    let diag = run_in_with(
        &work.0,
        &["--diagnostics=json", "-t", "htlm"],
        Some(b"hi\n"),
        |_| {},
    );
    assert_ne!(diag.code, 0);
    let parsed: serde_json::Value =
        serde_json::from_str(&diag.stderr).expect("valid diagnostic JSON");
    assert_eq!(parsed[0]["suggestion"], "html", "{parsed}");
    assert!(
        parsed[0]["help"].as_str().unwrap_or("").contains("html"),
        "{parsed}"
    );

    // 6. Completions include `convert` across all 4 shells.
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let comp = run_in(&work.0, &["completions", shell]);
        assert_eq!(comp.code, 0, "{shell}: {}", comp.stderr);
        assert!(
            comp.stdout.contains("convert"),
            "{shell} completions missing 'convert'"
        );
    }

    // 7. Doctor reports 194 highlighting languages (excluding internal helper).
    let doc = run_in(&work.0, &["doctor"]);
    assert_eq!(doc.code, 0, "{}", doc.stderr);
    assert!(
        doc.stdout.contains("highlight syntaxes: 194"),
        "doctor should report 194 languages:\n{}",
        doc.stdout
    );

    // 8. Plain `weavon setup` prints font-pack install commands.
    let setup = run_in(&work.0, &["setup"]);
    assert_eq!(setup.code, 0, "{}", setup.stderr);
    assert!(
        setup.stdout.contains("weavon setup --fonts list")
            && setup.stdout.contains("weavon setup --fonts cjk")
            && setup.stdout.contains("weavon setup --fonts all"),
        "{}",
        setup.stdout
    );

    // 9. `weavon git-setup` prints confirmation and writes resolved executable when not on PATH.
    let repo = work.path("repo");
    fs::create_dir_all(&repo).unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["init", "-q"])
            .status()
            .expect("git init")
            .success()
    );
    let gs = run_in_with(&repo, &["git-setup"], None, |cmd| {
        cmd.env("PATH", "/usr/bin:/bin:/opt/homebrew/bin");
    });
    assert_eq!(gs.code, 0, "{}", gs.stderr);
    assert!(
        !gs.stdout.trim().is_empty(),
        "git-setup should print a concise confirmation message"
    );
    let tc = Command::new("git")
        .current_dir(&repo)
        .args(["config", "--local", "--get", "diff.weavon.textconv"])
        .output()
        .expect("git config");
    let tc_str = String::from_utf8_lossy(&tc.stdout);
    assert!(
        tc_str.contains(WEAVON) && tc_str.ends_with(" extract --format markdown --\n"),
        "textconv should resolve current_exe when weavon is not on PATH: {tc_str:?}"
    );

    // 10. `weavon diff --exit-code` returns 1 on differences and 0 on identical docs.
    work.write("a.md", "Hello world.\n");
    work.write("b.md", "Hello rust.\n");
    let diff_same = run_in(&work.0, &["diff", "--exit-code", "a.md", "a.md"]);
    assert_eq!(diff_same.code, 0, "{}", diff_same.stderr);
    let diff_changed = run_in(&work.0, &["diff", "--exit-code", "a.md", "b.md"]);
    assert_eq!(diff_changed.code, 1, "{}", diff_changed.stderr);
}

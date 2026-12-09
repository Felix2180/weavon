//! The limits of `weavon mcp`.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a failed command or temp file operation stops the test"
)]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use weavon_archive::zip::ArchiveWriter;

const WEAVON: &str = env!("CARGO_BIN_EXE_weavon");
static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct Work(PathBuf);

impl Work {
    fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "weavon-mcp-limits-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join(name), bytes).expect("write input");
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn convert(work: &Work, options: &[&str], path: &str, to: &str) -> (i32, Value) {
    let root = work.0.to_string_lossy().into_owned();
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": "convert", "arguments": {"path": path, "to": to}},
    });
    let mut child = Command::new(WEAVON)
        .args(["mcp", "--root", &root])
        .args(options)
        .current_dir(&work.0)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", work.0.join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("weavon starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(format!("{call}\n").as_bytes())
        .expect("the call is written");
    let output = child.wait_with_output().expect("weavon ends");
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 output");
    let reply: Value = serde_json::from_str(stdout.trim()).unwrap_or(Value::Null);
    (output.status.code().unwrap_or(-1), reply["result"].clone())
}

fn result_text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or_default()
}

fn docx(body: &str) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    let mut zip = ArchiveWriter::new();
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        ("word/document.xml", &document),
    ];
    for (name, text) in parts {
        zip.write_deflated(name, text.as_bytes())
            .expect("write part");
    }
    zip.finish().expect("finish package")
}

const XML_NODES: usize = 160_000;
const NODES_PER_PARAGRAPH: usize = 4;

#[test]
fn a_long_valid_docx_converts_through_mcp() {
    let work = Work::new("long");
    let paragraphs = XML_NODES / NODES_PER_PARAGRAPH;
    let body: String = (0..paragraphs)
        .map(|n| format!("<w:p><w:r><w:t>Paragraph {n}.</w:t></w:r></w:p>"))
        .collect();
    work.write("long.docx", &docx(&body));
    let (code, result) = convert(&work, &[], "long.docx", "markdown");
    assert_eq!(code, 0);
    assert_eq!(result["isError"], false, "{}", result_text(&result));
    let text = result_text(&result);
    assert!(
        text.starts_with("Paragraph 0.\n\nParagraph 1.\n"),
        "{text:.200}"
    );
    let last = format!("Paragraph {}.\n", paragraphs - 1);
    assert!(text.ends_with(&last), "{text:.200}");
}

#[test]
fn the_input_limit_follows_the_max_input_option() {
    let work = Work::new("input");
    work.write("big.md", "word ".repeat(300_000).as_bytes());
    let (_, refused) = convert(&work, &["--max-input", "1"], "big.md", "plain");
    assert_eq!(refused["isError"], true);
    assert!(result_text(&refused).starts_with("big.md: "), "{refused}");
    let (_, converted) = convert(&work, &[], "big.md", "plain");
    assert_eq!(converted["isError"], false, "{}", result_text(&converted));
}

const MIB: usize = 1 << 20;
const ARCHIVE_LIMIT_OF_MAX_INPUT_1: usize = 4 * MIB;
const ARCHIVE_LIMIT_OF_DEFAULT_MAX_INPUT: usize = 4 * 64 * MIB;
const UNPACKED_DOCUMENT: usize = 6 * MIB;

#[test]
fn the_archive_limit_follows_the_input_limit() {
    const {
        assert!(ARCHIVE_LIMIT_OF_MAX_INPUT_1 < UNPACKED_DOCUMENT);
        assert!(UNPACKED_DOCUMENT < ARCHIVE_LIMIT_OF_DEFAULT_MAX_INPUT);
    }
    let work = Work::new("archive");
    let spaces = " ".repeat(UNPACKED_DOCUMENT);
    work.write(
        "wide.docx",
        &docx(&format!(
            r#"<w:p><w:r><w:t xml:space="preserve">Start.{spaces}End.</w:t></w:r></w:p>"#
        )),
    );
    let (_, refused) = convert(&work, &["--max-input", "1"], "wide.docx", "plain");
    assert_eq!(refused["isError"], true);
    assert!(result_text(&refused).contains("limit"), "{refused}");
    let (_, converted) = convert(&work, &[], "wide.docx", "plain");
    assert_eq!(converted["isError"], false, "{}", result_text(&converted));
}

#[test]
fn max_input_must_be_a_positive_number_of_mebibytes() {
    let work = Work::new("option");
    for value in ["0", "lots"] {
        let (code, _) = convert(&work, &["--max-input", value], "none.md", "plain");
        assert_eq!(code, 6, "--max-input {value}");
    }
}

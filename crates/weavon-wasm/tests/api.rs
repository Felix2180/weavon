//! Host tests of the safe operations of `weavon-wasm`.

#![allow(clippy::unwrap_used, clippy::panic, missing_docs)]

use serde_json::{Value, json};
use weavon_wasm::api::{
    self, CODE_CONVERT, CODE_INVALID_ARG, CODE_OK, CODE_UTF8, MAX_INPUT_BYTES, WasmOutput,
};

/// A PNG image of 1 x 1 pixel.
const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn request(value: Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

fn text(output: &WasmOutput) -> String {
    String::from_utf8(output.data.clone()).unwrap()
}

/// Asserts that an operation failed with `code` and returns the message.
fn error(output: &WasmOutput, code: i32) -> String {
    assert_eq!(output.code, code, "{}", text(output));
    let value: Value = serde_json::from_slice(&output.data).unwrap();
    value["error"].as_str().unwrap().to_owned()
}

fn convert(value: Value) -> WasmOutput {
    api::convert(&request(value))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in bytes.chunks(3) {
        let n = group
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..=group.len() {
            out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

#[test]
fn version_lists_the_versions_and_features() {
    let output = api::version();
    assert!(output.is_ok());
    let value: Value = serde_json::from_slice(&output.data).unwrap();
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["pandoc_version"], "3.14");
    let features: Vec<&str> = value["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|feature| feature.as_str().unwrap())
        .collect();
    assert!(features.contains(&"markdown"));
    assert!(features.contains(&"html"));
    assert_eq!(features.contains(&"pdf"), cfg!(feature = "pdf"));
}

#[test]
fn sniff_format_finds_text_and_zip_formats() {
    let format = |bytes: &[u8]| -> Value {
        let output = api::sniff_format(bytes);
        assert!(output.is_ok());
        serde_json::from_slice::<Value>(&output.data).unwrap()["format"].clone()
    };
    assert_eq!(format(b"<!DOCTYPE html><html><body></body></html>"), "html");
    assert_eq!(format(b"\\documentclass{article}\n"), "latex");
    assert_eq!(format(b""), Value::Null);
    assert_eq!(format(b"plain words"), Value::Null);
    // A ZIP archive with one stored entry `word/document.xml` is a DOCX file.
    let name = b"word/document.xml";
    let mut zip = b"PK\x03\x04\x14\x00\x00\x00\x00\x00".to_vec();
    zip.extend_from_slice(&[0; 16]);
    zip.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
    zip.extend_from_slice(&[0, 0]);
    zip.extend_from_slice(name);
    assert_eq!(format(&zip), "docx");
    // PDF has a signature at byte 0. Text that mentions it is not PDF.
    assert_eq!(format(b"%PDF-1.7\n1 0 obj\n"), "pdf");
    assert_eq!(format(b"Explain %PDF-1.7\n"), Value::Null);
}

#[test]
fn converts_markdown_to_html_in_each_mode() {
    let output = convert(json!({ "input": "*hi*", "to": "html" }));
    assert_eq!(text(&output), "<p><em>hi</em></p>\n");
    let output = convert(json!({ "input": "*hi*", "to": "html", "compat": "pandoc-3.13" }));
    assert_eq!(text(&output), "<p><em>hi</em></p>\n");
    let output = convert(json!({ "input": "# T\n\nx", "to": "markdown", "from": "markdown" }));
    assert_eq!(text(&output), "# T\n\nx\n");
}

#[test]
fn standalone_output_uses_the_default_template() {
    let output = convert(json!({
        "input": "---\ntitle: Doc\n---\n\nBody",
        "to": "html",
        "standalone": true,
    }));
    assert!(output.is_ok(), "{}", text(&output));
    let html = text(&output);
    assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
    assert!(html.contains("<title>Doc</title>"), "{html}");
    assert!(
        html.contains(&format!(
            "<meta name=\"generator\" content=\"weavon {}\" />",
            weavon::WEAVON_VERSION
        )),
        "{html}"
    );
    assert!(!html.contains("content=\"pandoc \""), "{html}");

    let compat_output = convert(json!({
        "input": "---\ntitle: Doc\n---\n\nBody",
        "to": "html",
        "standalone": true,
        "compat": "pandoc-3.14",
    }));
    assert!(compat_output.is_ok(), "{}", text(&compat_output));
    let compat_html = text(&compat_output);
    assert!(
        compat_html.contains(&format!(
            "<meta name=\"generator\" content=\"pandoc {}\" />",
            weavon::PANDOC_VERSION
        )),
        "{compat_html}"
    );
}

#[test]
fn svg_math_is_a_native_feature() {
    let output = convert(json!({ "input": "$x^2$", "to": "html", "math": "svg" }));
    assert!(output.is_ok(), "{}", text(&output));
    assert!(text(&output).contains("<svg"));
    let output = convert(json!({
        "input": "$x^2$", "to": "html", "math": "svg", "compat": "pandoc-3.13",
    }));
    assert!(error(&output, CODE_INVALID_ARG).contains("native mode"));
    let output = convert(json!({ "input": "$x$", "to": "html", "math": "katex" }));
    error(&output, CODE_INVALID_ARG);
}

#[test]
fn compat_mode_refuses_native_read_options() {
    for field in ["main_content", "clean"] {
        let output = convert(json!({
            "input": "a", "to": "html", "compat": "pandoc-3.13", field: true,
        }));
        assert!(
            error(&output, CODE_INVALID_ARG).contains("native mode"),
            "{field}"
        );
    }
    let output = convert(json!({
        "input": "a", "to": "html", "compat": "pandoc-3.13", "base_url": "https://x.org/",
    }));
    assert!(error(&output, CODE_INVALID_ARG).contains("native mode"));
    let output = convert(json!({ "input": "a", "to": "html", "clean": true }));
    assert_eq!(text(&output), "<p>a</p>\n");
}

#[test]
fn input_comes_from_text_or_base64_and_not_both() {
    let output = convert(json!({ "input_base64": base64(b"*hi*"), "to": "html" }));
    assert_eq!(text(&output), "<p><em>hi</em></p>\n");
    let output = convert(json!({ "input": "a", "input_base64": "YQ==", "to": "html" }));
    assert!(error(&output, CODE_INVALID_ARG).contains("not both"));
    let output = convert(json!({ "to": "html" }));
    error(&output, CODE_INVALID_ARG);
    let output = convert(json!({ "input_base64": "!!!", "to": "html" }));
    assert!(error(&output, CODE_INVALID_ARG).contains("input_base64"));
    // Text input that is not UTF-8 is a UTF-8 error without double space when source is empty.
    let output =
        convert(json!({ "input_base64": base64(b"a\xffb"), "from": "markdown", "to": "html" }));
    let utf8_err = error(&output, CODE_UTF8);
    assert!(!utf8_err.contains("in  at"), "{utf8_err}");
    assert!(
        utf8_err.starts_with("UTF-8 decoding error at byte offset 1 (ff)."),
        "{utf8_err}"
    );
}

#[test]
fn requests_that_are_not_valid_give_clean_errors() {
    error(&api::convert(b"{not json"), CODE_INVALID_ARG);
    error(&api::convert(b"\xff"), CODE_UTF8);
    let output = convert(json!({ "input": "a", "to": "html", "standlone": true }));
    assert!(error(&output, CODE_INVALID_ARG).contains("standlone"));
    let output = convert(json!({ "input": "a", "to": "no-such-format" }));
    error(&output, CODE_CONVERT);
    let output = convert(json!({ "input": "a", "from": "no-such-format", "to": "html" }));
    error(&output, CODE_CONVERT);
    let output = convert(json!({ "input": "a", "to": "html", "compat": "pandoc-2" }));
    error(&output, CODE_INVALID_ARG);
}

#[test]
fn an_input_above_the_limit_is_an_argument_error() {
    let big = "a".repeat(MAX_INPUT_BYTES + 1);
    let output = convert(json!({ "input": big, "to": "html" }));
    assert!(error(&output, CODE_INVALID_ARG).contains("limit"));
}

#[test]
fn pdf_requests_are_checked() {
    let output = convert(json!({ "input": "a", "to": "html", "pdf_engine": "embedded" }));
    assert!(error(&output, CODE_INVALID_ARG).contains("pdf_engine"));
    let output = convert(json!({ "input": "a", "to": "pdf", "compat": "pandoc-3.13" }));
    assert!(error(&output, CODE_INVALID_ARG).contains("native mode"));
    let output = convert(json!({ "input": "a", "to": "pdf", "pdf_engine": "lualatex" }));
    assert!(error(&output, CODE_INVALID_ARG).contains("embedded"));
    if !cfg!(feature = "pdf") {
        let output = convert(json!({ "input": "a", "to": "pdf" }));
        assert!(error(&output, CODE_INVALID_ARG).contains("feature"));
    }
}

#[test]
fn media_paths_must_be_safe_and_relative() {
    for path in [
        "../secret.png",
        "/etc/passwd",
        "a/../b.png",
        "a//b.png",
        "C:x.png",
        "a\\b.png",
        "",
        "NUL.png",
        "dir/",
    ] {
        let output = convert(json!({
            "input": "![](a.png)", "to": "html", "media": { path: PNG_BASE64 },
        }));
        assert!(
            error(&output, CODE_INVALID_ARG).contains("safe"),
            "path {path:?}"
        );
    }
    let output = convert(json!({
        "input": "![](img/a.png)", "to": "html", "media": { "img/a.png": PNG_BASE64 },
    }));
    assert!(output.is_ok(), "{}", text(&output));
    let output = convert(json!({
        "input": "x", "to": "html", "media": { "a.png": "%%%" },
    }));
    assert!(error(&output, CODE_INVALID_ARG).contains("a.png"));
}

#[test]
fn deep_input_does_not_overflow_the_stack() {
    // Match `build.rs`'s 8 MiB WebAssembly stack (`-zstack-size=8388608`), since
    // host debug test threads default to 2 MiB and have much larger unoptimized
    // stack frames than optimized wasm32 builds.
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(|| {
            let html = format!("{}<p>deep</p>{}", "<div>".repeat(80), "</div>".repeat(80));
            let ok = convert(json!({ "input": html, "from": "html", "to": "markdown" }));
            assert!(ok.is_ok(), "{}", text(&ok));
            assert!(text(&ok).contains("deep"));

            let deep = format!("{}x", "> ".repeat(5_000));
            let output = convert(json!({ "input": deep, "to": "html" }));
            assert!(output.code == CODE_OK || output.code == CODE_CONVERT);
            let deep = format!("{}x{}", "[".repeat(20_000), "]".repeat(20_000));
            let output = convert(json!({ "input": deep, "to": "json" }));
            assert!(output.code == CODE_OK || output.code == CODE_CONVERT);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn diff_marks_the_changes() {
    let output = api::diff(&request(
        json!({ "old": "one two\n", "new": "one three\n" }),
    ));
    assert!(output.is_ok(), "{}", text(&output));
    let marked = text(&output);
    assert!(
        marked.contains("{--two--}") || marked.contains("{~~two~>three~~}"),
        "{marked}"
    );
    let output = api::diff(&request(json!({
        "old": "a\n", "new": "b\n", "to": "html", "author": "Ann", "date": "2026-01-01",
    })));
    assert!(output.is_ok(), "{}", text(&output));
    assert!(text(&output).contains("Ann"));
    let output = api::diff(&request(json!({ "old": "a", "new": "b", "to": "odt" })));
    error(&output, CODE_INVALID_ARG);
}

#[test]
fn chunk_writes_json_lines_and_clamps_the_token_counts() {
    let input = "# One\n\nAlpha beta.\n\n# Two\n\nGamma delta.\n";
    let output = api::chunk(&request(json!({ "input": input, "max_tokens": 64 })));
    assert!(output.is_ok(), "{}", text(&output));
    let lines: Vec<Value> = text(&output)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(lines.len() >= 2);
    let output = api::chunk(&request(json!({
        "input": input, "max_tokens": 0, "overlap_tokens": 1_000_000_000_u64,
    })));
    assert!(output.is_ok(), "{}", text(&output));
}

#[test]
fn lint_writes_each_format() {
    let input = "# A\n\n### C\n\n[x](#missing)\n";
    let output = api::lint(&request(json!({ "input": input })));
    assert!(output.is_ok(), "{}", text(&output));
    let _: Value = serde_json::from_slice(&output.data).unwrap();
    let output = api::lint(&request(json!({ "input": input, "format": "sarif" })));
    let sarif: Value = serde_json::from_slice(&output.data).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    let output = api::lint(&request(json!({ "input": input, "format": "human" })));
    assert!(output.is_ok());
    let output = api::lint(&request(json!({ "input": input, "format": "xml" })));
    error(&output, CODE_INVALID_ARG);
}

/// A build without the `pdf` feature does not know the `pdf` reader. A
/// test run of several packages can turn on `weavon/reader-pdf` through
/// another package, so the test asks the registry which case applies.
#[cfg(not(feature = "pdf"))]
#[test]
fn pdf_input_needs_the_pdf_reader() {
    let compiled = weavon::formats::reader_with_mode("pdf", weavon::CompatMode::Native).is_some();
    let input = base64(b"%PDF-1.7\n%%EOF\n");
    for from in [json!("pdf"), Value::Null] {
        let output = convert(json!({ "input_base64": input, "from": from, "to": "markdown" }));
        let message = error(&output, CODE_CONVERT);
        assert_eq!(
            !message.starts_with("Unknown input format 'pdf'"),
            compiled,
            "{message}"
        );
    }
}

#[cfg(feature = "pdf")]
mod pdf {
    use super::*;

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    #[test]
    fn writes_tagged_pdf_with_an_inline_image() {
        let input = format!("# Title\n\nText.\n\n![A dot](data:image/png;base64,{PNG_BASE64})\n");
        let output = convert(json!({ "input": input, "to": "pdf", "source_date_epoch": 0 }));
        assert!(output.is_ok(), "{}", text(&output));
        let pdf = &output.data;
        assert!(pdf.starts_with(b"%PDF-1.7"));
        for marker in [&b"/Subtype /Image"[..], b"/MarkInfo", b"/StructTreeRoot"] {
            assert!(contains(pdf, marker), "{}", String::from_utf8_lossy(marker));
        }
        let again = convert(json!({ "input": input, "to": "pdf", "source_date_epoch": 0 }));
        assert_eq!(output.data, again.data);
    }

    #[test]
    fn reads_images_from_the_media_map() {
        let output = convert(json!({
            "input": "![A dot](img/dot.png)\n",
            "to": "pdf",
            "pdf_engine": "embedded",
            "media": { "img/dot.png": PNG_BASE64 },
        }));
        assert!(output.is_ok(), "{}", text(&output));
        assert!(contains(&output.data, b"/Subtype /Image"));
    }

    #[test]
    fn diff_writes_pdf() {
        let output = api::diff(&request(json!({ "old": "a\n", "new": "b\n", "to": "pdf" })));
        assert!(output.is_ok(), "{}", text(&output));
        assert!(output.data.starts_with(b"%PDF-1.7"));
    }

    #[test]
    fn reads_pdf_input_in_native_mode_only() {
        let source = "# Title\n\nHello *world* paragraph.\n\n- one\n- two\n";
        let pdf = convert(json!({ "input": source, "to": "pdf" }));
        assert!(output_is_pdf(&pdf));
        let input = base64(&pdf.data);
        for from in [json!("pdf"), Value::Null] {
            let output = convert(json!({ "input_base64": input, "from": from, "to": "markdown" }));
            assert_eq!(text(&output), source, "{from}");
        }
        let output = convert(json!({
            "input_base64": input, "from": "pdf", "to": "markdown", "compat": "pandoc-3.13",
        }));
        assert_eq!(
            error(&output, CODE_CONVERT),
            "Unknown input format 'pdf'\nPandoc can convert to PDF, but not from PDF."
        );
    }

    fn output_is_pdf(output: &WasmOutput) -> bool {
        output.is_ok() && output.data.starts_with(b"%PDF-1.7")
    }
}

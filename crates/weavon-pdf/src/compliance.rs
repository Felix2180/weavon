//! Built-in structural compliance validation for PDF/A-2u (ISO 19005-2) and
//! PDF/UA-1 (ISO 14289-1), plus PDF redaction audit extraction.
//!
//! All parsing reuses the bounded [`crate::reader`] parser and stream decoder
//! so hostile or malformed PDFs cannot cause unbounded memory or CPU use.

use std::collections::HashSet;
use std::fmt::Write as _;

use weavon_ast::json::JsonWriter;
use weavon_core::{Context, Result};

use crate::reader::budget::{Budget, Steps};
use crate::reader::cmap;
use crate::reader::content::{self, ResourceCache, TextRun};
use crate::reader::document::{Document, Page};
use crate::reader::parser::{Dict, Lexer, Object, Parser, Token, is_delimiter, is_white};
use crate::reader::text::text_string;

/// Maximum number of structure-tree nodes traversed during compliance checks.
const MAX_STRUCT_NODES: usize = 100_000;

/// Maximum number of action/outline nodes visited when checking forbidden actions.
const MAX_ACTION_NODES: usize = 50_000;

/// Maximum number of resource/XObject dictionaries traversed for font or audit inspection.
const MAX_RESOURCE_NODES: usize = 10_000;

/// Maximum nesting depth of Form XObject recursion during compliance and audit walks.
const MAX_XOBJECT_DEPTH: usize = 16;

/// Target PDF compliance standard(s) for [`check_pdf_compliance`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComplianceStandard {
    /// PDF/A-2b (ISO 19005-2, Level B).
    PdfA2b,
    /// PDF/A-2u (ISO 19005-2, Level U).
    PdfA2u,
    /// PDF/UA-1 (ISO 14289-1).
    PdfUa1,
    /// Both PDF/A-2u and PDF/UA-1.
    All,
}

impl ComplianceStandard {
    /// Parses a compliance standard selector: `pdfa-2b`, `a-2b`, `pdfa-2u`, `a-2u`,
    /// `pdfa`, `pdfua-1`, `ua-1`, `pdfua`, or `all`.
    pub fn parse(text: &str) -> Option<Self> {
        let lower = text.trim().to_ascii_lowercase();
        let compact: String = lower
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | '/' | ' '))
            .collect();
        match compact.as_str() {
            "pdfa2b" | "a2b" => Some(Self::PdfA2b),
            "pdfa2u" | "a2u" | "pdfa" => Some(Self::PdfA2u),
            "pdfua1" | "ua1" | "pdfua" => Some(Self::PdfUa1),
            "all" | "both" => Some(Self::All),
            _ => None,
        }
    }

    /// Returns the canonical CLI name (`pdfa-2b`, `pdfa-2u`, `pdfua-1`, or `all`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PdfA2b => "pdfa-2b",
            Self::PdfA2u => "pdfa-2u",
            Self::PdfUa1 => "pdfua-1",
            Self::All => "all",
        }
    }
}

/// Result of one individual structural compliance check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComplianceCheck {
    /// Stable check identifier (for example `pdfa.output_intents` or `pdfua.lang`).
    pub id: String,
    /// Standard the check belongs to (`pdfa-2u` or `pdfua-1`).
    pub standard: &'static str,
    /// `true` when the PDF satisfies this requirement.
    pub passed: bool,
    /// Human-readable summary of what passed or failed.
    pub message: String,
}

/// Structured result of [`check_pdf_compliance`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComplianceReport {
    /// Standard(s) checked.
    pub standard: ComplianceStandard,
    /// `true` iff every check in [`Self::checks`] passed.
    pub passed: bool,
    /// Individual check outcomes in deterministic order.
    pub checks: Vec<ComplianceCheck>,
}

impl ComplianceReport {
    /// Formats the report as human-readable text.
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        let status = if self.passed { "PASS" } else { "FAIL" };
        let passed_count = self.checks.iter().filter(|c| c.passed).count();
        let _ = writeln!(
            out,
            "PDF compliance check ({}): {status} ({passed_count}/{} checks passed)",
            self.standard.as_str(),
            self.checks.len()
        );
        for check in &self.checks {
            let mark = if check.passed { "PASS" } else { "FAIL" };
            let _ = writeln!(
                out,
                "  [{mark}] {} ({}): {}",
                check.id, check.standard, check.message
            );
        }
        out
    }

    /// Formats the report as a JSON object string.
    pub fn format_json(&self) -> String {
        let mut out = JsonWriter::pretty(2);
        out.object(|w| {
            w.field_str("standard", self.standard.as_str());
            w.field_bool("passed", self.passed);
            w.field("checks", |w| {
                w.array(|w| {
                    for check in &self.checks {
                        w.item(|w| {
                            w.object(|w| {
                                w.field_str("id", &check.id);
                                w.field_str("standard", check.standard);
                                w.field_bool("passed", check.passed);
                                w.field_str("message", &check.message);
                            });
                        });
                    }
                });
            });
        });
        let mut text = out.into_string();
        text.push('\n');
        text
    }
}

#[inline(never)]
fn push_check(
    checks: &mut Vec<ComplianceCheck>,
    id: &str,
    standard: &'static str,
    passed: bool,
    message: String,
) {
    checks.push(ComplianceCheck {
        id: id.to_owned(),
        standard,
        passed,
        message,
    });
}

#[inline(never)]
fn push_check_str(
    checks: &mut Vec<ComplianceCheck>,
    id: &str,
    standard: &'static str,
    passed: bool,
    message: &str,
) {
    push_check(checks, id, standard, passed, message.to_owned());
}

/// Validates PDF bytes against PDF/A-2u, PDF/UA-1, or both.
///
/// Never panics on malformed, truncated, or encrypted input; parse failures
/// are recorded as failed checks in the returned [`ComplianceReport`].
pub fn check_pdf_compliance(bytes: &[u8], standard: ComplianceStandard) -> ComplianceReport {
    let run_pdfa = matches!(
        standard,
        ComplianceStandard::PdfA2b | ComplianceStandard::PdfA2u | ComplianceStandard::All
    );
    let pdfa_level = if standard == ComplianceStandard::PdfA2b {
        'B'
    } else {
        'U'
    };
    let pdfa_label = if standard == ComplianceStandard::PdfA2b {
        "pdfa-2b"
    } else {
        "pdfa-2u"
    };
    let run_ua1 = matches!(
        standard,
        ComplianceStandard::PdfUa1 | ComplianceStandard::All
    );
    let mut checks = Vec::new();

    if run_pdfa {
        let (ok, msg) = check_header_and_binary_comment(bytes);
        push_check(&mut checks, "pdfa.header", pdfa_label, ok, msg);
    }

    let context = Context::pure();
    let mut doc = match Document::open_raw(bytes, &context) {
        Ok(doc) => doc,
        Err(err) => {
            let std_label = if run_pdfa { pdfa_label } else { "pdfua-1" };
            push_check(
                &mut checks,
                "pdf.parse",
                std_label,
                false,
                format!("PDF structure could not be parsed: {err}"),
            );
            return ComplianceReport {
                standard,
                passed: false,
                checks,
            };
        }
    };

    let encrypted = doc.is_encrypted();
    if run_pdfa {
        push_check_str(
            &mut checks,
            "pdfa.no_encryption",
            pdfa_label,
            !encrypted,
            if encrypted {
                "Trailer contains /Encrypt; PDF/A-2 forbids encryption."
            } else {
                "No /Encrypt dictionary present."
            },
        );
        let (id_ok, id_msg) = check_trailer_id(&mut doc);
        push_check(&mut checks, "pdfa.trailer_id", pdfa_label, id_ok, id_msg);
    }

    if encrypted {
        if run_pdfa {
            for id in [
                "pdfa.xmp_metadata",
                "pdfa.output_intents",
                "pdfa.fonts_embedded",
                "pdfa.fonts_to_unicode",
                "pdfa.no_forbidden_actions",
            ] {
                if id == "pdfa.fonts_to_unicode" && pdfa_level == 'B' {
                    continue;
                }
                push_check_str(
                    &mut checks,
                    id,
                    pdfa_label,
                    false,
                    "Skipped because the PDF is encrypted.",
                );
            }
        }
        if run_ua1 {
            push_check_str(
                &mut checks,
                "pdfua.no_encryption",
                "pdfua-1",
                false,
                "PDF is encrypted and cannot be validated for PDF/UA-1.",
            );
        }
        return ComplianceReport {
            standard,
            passed: false,
            checks,
        };
    }

    let catalog = match doc.catalog() {
        Ok(cat) => cat,
        Err(err) => {
            let std_label = if run_pdfa { pdfa_label } else { "pdfua-1" };
            push_check(
                &mut checks,
                "pdf.catalog",
                std_label,
                false,
                format!("Document catalog is invalid: {err}"),
            );
            return ComplianceReport {
                standard,
                passed: false,
                checks,
            };
        }
    };

    let pages = match doc.pages() {
        Ok(pages) => pages,
        Err(err) => {
            let std_label = if run_pdfa { pdfa_label } else { "pdfua-1" };
            push_check(
                &mut checks,
                "pdf.pages",
                std_label,
                false,
                format!("Page tree is invalid: {err}"),
            );
            return ComplianceReport {
                standard,
                passed: false,
                checks,
            };
        }
    };

    let xmp_xml = extract_xmp(&mut doc, &catalog);
    let font_check = (run_pdfa || run_ua1).then(|| check_fonts(&mut doc, &pages));

    if run_pdfa {
        let (xmp_ok, xmp_msg) = check_pdfa_xmp(xmp_xml.as_deref(), pdfa_level);
        push_check(
            &mut checks,
            "pdfa.xmp_metadata",
            pdfa_label,
            xmp_ok,
            xmp_msg,
        );

        let (oi_ok, oi_msg) = check_output_intents(&mut doc, &catalog, &pages);
        push_check(
            &mut checks,
            "pdfa.output_intents",
            pdfa_label,
            oi_ok,
            oi_msg,
        );

        if let Some((embed_ok, ref embed_msg, tounicode_ok, ref tounicode_msg)) = font_check {
            push_check(
                &mut checks,
                "pdfa.fonts_embedded",
                pdfa_label,
                embed_ok,
                embed_msg.clone(),
            );
            if pdfa_level == 'U' {
                push_check(
                    &mut checks,
                    "pdfa.fonts_to_unicode",
                    pdfa_label,
                    tounicode_ok,
                    tounicode_msg.clone(),
                );
            }
        }

        let (act_ok, act_msg) = check_no_forbidden_actions(&mut doc, &catalog, &pages);
        push_check(
            &mut checks,
            "pdfa.no_forbidden_actions",
            pdfa_label,
            act_ok,
            act_msg,
        );
    }

    if run_ua1 {
        let (ua_xmp_ok, ua_xmp_msg) = check_pdfua_xmp(xmp_xml.as_deref());
        push_check(
            &mut checks,
            "pdfua.xmp_metadata",
            "pdfua-1",
            ua_xmp_ok,
            ua_xmp_msg,
        );

        let (mark_ok, mark_msg) = check_mark_info(&mut doc, &catalog);
        push_check(&mut checks, "pdfua.mark_info", "pdfua-1", mark_ok, mark_msg);

        let (vp_ok, vp_msg) = check_viewer_preferences(&mut doc, &catalog);
        push_check(
            &mut checks,
            "pdfua.viewer_preferences",
            "pdfua-1",
            vp_ok,
            vp_msg,
        );

        let (lang_ok, lang_msg) = check_catalog_lang(&mut doc, &catalog);
        push_check(&mut checks, "pdfua.lang", "pdfua-1", lang_ok, lang_msg);

        let (title_ok, title_msg) = check_xmp_title(xmp_xml.as_deref());
        push_check(
            &mut checks,
            "pdfua.xmp_title",
            "pdfua-1",
            title_ok,
            title_msg,
        );

        if let Some((embed_ok, embed_msg, tounicode_ok, tounicode_msg)) = font_check {
            push_check(
                &mut checks,
                "pdfua.fonts_embedded",
                "pdfua-1",
                embed_ok,
                embed_msg,
            );
            push_check(
                &mut checks,
                "pdfua.fonts_to_unicode",
                "pdfua-1",
                tounicode_ok,
                tounicode_msg,
            );
        }

        let (tree_ok, tree_msg) = check_struct_tree_root(&mut doc, &catalog);
        push_check(
            &mut checks,
            "pdfua.struct_tree_root",
            "pdfua-1",
            tree_ok,
            tree_msg,
        );

        let (head_ok, head_msg) = check_heading_hierarchy(&mut doc, &catalog);
        push_check(
            &mut checks,
            "pdfua.heading_hierarchy",
            "pdfua-1",
            head_ok,
            head_msg,
        );

        let (fig_ok, fig_msg) = check_figure_alt(&mut doc, &catalog, &pages);
        push_check(&mut checks, "pdfua.figure_alt", "pdfua-1", fig_ok, fig_msg);

        let (link_ok, link_msg) = check_link_annotations(&mut doc, &pages);
        push_check(
            &mut checks,
            "pdfua.link_annotations",
            "pdfua-1",
            link_ok,
            link_msg,
        );

        let (tabs_ok, tabs_msg) = check_page_tabs(&mut doc, &pages);
        push_check(&mut checks, "pdfua.page_tabs", "pdfua-1", tabs_ok, tabs_msg);

        let (mc_ok, mc_msg) = check_balanced_marked_content(&mut doc, &pages);
        push_check(
            &mut checks,
            "pdfua.balanced_marked_content",
            "pdfua-1",
            mc_ok,
            mc_msg,
        );
    }

    let passed = checks.iter().all(|c| c.passed);
    ComplianceReport {
        standard,
        passed,
        checks,
    }
}

fn check_header_and_binary_comment(bytes: &[u8]) -> (bool, String) {
    let valid_version = bytes.len() >= 8
        && bytes.starts_with(b"%PDF-1.")
        && matches!(bytes[7], b'4'..=b'7')
        && bytes.get(8).is_some_and(|&b| b == b'\n' || b == b'\r');
    if !valid_version {
        let preview = std::str::from_utf8(&bytes[..bytes.len().min(12)]).unwrap_or("<binary>");
        return (
            false,
            format!("Expected %PDF-1.4 through %PDF-1.7 header at byte 0, found '{preview}'."),
        );
    }
    let version = std::str::from_utf8(&bytes[..8]).unwrap_or("%PDF-1.x");
    let Some(nl) = bytes[..bytes.len().min(64)]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
    else {
        return (false, format!("Missing newline after {version} header."));
    };
    let mut pos = nl;
    while matches!(bytes.get(pos), Some(b'\n' | b'\r')) {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'%') {
        return (
            false,
            format!("Missing binary comment line (%...) immediately after {version} header."),
        );
    }
    let line_end = bytes[pos..bytes.len().min(pos + 64)]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .map_or(bytes.len().min(pos + 64), |rel| pos + rel);
    let high_bytes = bytes
        .get(pos + 1..line_end)
        .unwrap_or_default()
        .iter()
        .filter(|&&b| b >= 0x80)
        .count();
    if high_bytes < 4 {
        return (
            false,
            format!(
                "Binary comment line has only {high_bytes} high-bit byte(s); PDF/A-2u requires at least 4 bytes >= 0x80."
            ),
        );
    }
    (
        true,
        format!("Header is {version} followed by a 4-byte binary comment."),
    )
}

fn check_trailer_id(doc: &mut Document<'_>) -> (bool, String) {
    let Some(id_obj) = doc.trailer.get("ID").cloned() else {
        return (false, "Trailer is missing required /ID array.".to_owned());
    };
    let resolved = match doc.resolve(&id_obj) {
        Ok(obj) => obj,
        Err(err) => return (false, format!("Trailer /ID could not be resolved: {err}")),
    };
    let Some(items) = resolved.as_array() else {
        return (false, "Trailer /ID is not an array.".to_owned());
    };
    if items.len() != 2 {
        return (
            false,
            format!("Trailer /ID has {} element(s); expected 2.", items.len()),
        );
    }
    for (idx, item) in items.iter().enumerate() {
        let Ok(val) = doc.resolve(item) else {
            return (false, format!("Trailer /ID[{idx}] could not be resolved."));
        };
        if val.as_bytes().is_none_or(|b| b.is_empty()) {
            return (
                false,
                format!("Trailer /ID[{idx}] is not a non-empty byte string."),
            );
        }
    }
    (
        true,
        "Trailer contains a valid 2-element /ID array.".to_owned(),
    )
}

fn extract_xmp(doc: &mut Document<'_>, catalog: &Dict) -> Option<String> {
    let Ok(Object::Stream(stream)) = doc.lookup(catalog, "Metadata") else {
        return None;
    };
    let decoded = match doc.decode_stream(&stream) {
        Ok(Ok(bytes)) => bytes,
        _ => doc.raw_stream_bytes(&stream).to_vec(),
    };
    String::from_utf8(decoded).ok()
}

fn tag_has_attribute(tag: &str, prop: &str, expected: &str) -> bool {
    let inner = tag
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .map(str::trim)
        .unwrap_or("");
    if inner.is_empty()
        || inner.starts_with('/')
        || inner.starts_with('!')
        || inner.starts_with('?')
    {
        return false;
    }
    let inner = inner.strip_suffix('/').unwrap_or(inner).trim_end();
    let Some(after_name_idx) = inner.find(|c: char| c.is_ascii_whitespace()) else {
        return false;
    };
    let mut rest = inner[after_name_idx..].trim_start();
    while !rest.is_empty() {
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        if name.is_empty() {
            break;
        }
        rest = rest[name_end..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            break;
        };
        rest = after_eq.trim_start();
        let (quote, after_quote) = if let Some(s) = rest.strip_prefix('"') {
            ('"', s)
        } else if let Some(s) = rest.strip_prefix('\'') {
            ('\'', s)
        } else {
            break;
        };
        let Some(val_end) = after_quote.find(quote) else {
            break;
        };
        let val = &after_quote[..val_end];
        if name == prop
            && decode_xml_entities(val)
                .trim()
                .eq_ignore_ascii_case(expected)
        {
            return true;
        }
        rest = after_quote[val_end + quote.len_utf8()..].trim_start();
    }
    false
}

fn xmp_has_attribute(xml: &str, prop: &str, expected: &str) -> bool {
    let mut rest = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            match after.find("-->") {
                Some(end) => rest = &after[end + 3..],
                None => break,
            }
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            match after.find("]]>") {
                Some(end) => rest = &after[end + 3..],
                None => break,
            }
        } else if let Some(after) = rest.strip_prefix("<?") {
            match after.find("?>") {
                Some(end) => rest = &after[end + 2..],
                None => break,
            }
        } else if rest.starts_with('<') {
            let Some(tag) = scan_xml_tag(rest) else {
                let step = rest.chars().next().map_or(0, char::len_utf8);
                rest = &rest[step..];
                continue;
            };
            if tag_has_attribute(tag, prop, expected) {
                return true;
            }
            rest = &rest[tag.len()..];
        } else {
            let step = rest.chars().next().map_or(0, char::len_utf8);
            match rest[step..].find('<') {
                Some(next_lt) => rest = &rest[step + next_lt..],
                None => break,
            }
        }
    }
    false
}

fn xmp_property_equals(xml: &str, prop: &str, expected: &str) -> bool {
    if let Some(inner) = extract_xmp_element_text(xml, prop)
        && inner.trim().eq_ignore_ascii_case(expected)
    {
        return true;
    }
    xmp_has_attribute(xml, prop, expected)
}

fn check_pdfa_xmp(xmp: Option<&str>, level: char) -> (bool, String) {
    let Some(xml) = xmp else {
        return (
            false,
            "Catalog is missing readable /Metadata XMP stream.".to_owned(),
        );
    };
    let has_part = xmp_property_equals(xml, "pdfaid:part", "2");
    let expected = if level == 'B' { "B" } else { "U" };
    let has_conf = if level == 'B' {
        xmp_property_equals(xml, "pdfaid:conformance", "B")
            || xmp_property_equals(xml, "pdfaid:conformance", "U")
            || xmp_property_equals(xml, "pdfaid:conformance", "A")
    } else {
        xmp_property_equals(xml, "pdfaid:conformance", "U")
            || xmp_property_equals(xml, "pdfaid:conformance", "A")
    };
    match (has_part, has_conf) {
        (true, true) => (
            true,
            format!(
                "XMP metadata declares pdfaid:part=2 and pdfaid:conformance satisfying {expected}."
            ),
        ),
        (false, _) => (false, "XMP metadata is missing pdfaid:part=2.".to_owned()),
        (true, false) => (
            false,
            format!("XMP metadata is missing pdfaid:conformance={expected}."),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IccColorSpace {
    Rgb,
    Cmyk,
    Gray,
}

impl IccColorSpace {
    fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Cmyk => "CMYK",
            Self::Gray => "GRAY",
        }
    }

    fn expected_components(self) -> i64 {
        match self {
            Self::Rgb => 3,
            Self::Cmyk => 4,
            Self::Gray => 1,
        }
    }
}

/// Validates an uncompressed ICC profile header (ISO 15076-1 / ICC.1) and optional `/N` entry.
fn validate_icc_profile(
    decoded: &[u8],
    stream_dict: &Dict,
    doc: &mut Document<'_>,
) -> std::result::Result<IccColorSpace, String> {
    if decoded.len() < 128 {
        return Err(format!(
            "ICC profile is too short ({} bytes; minimum ICC header is 128 bytes)",
            decoded.len()
        ));
    }
    let declared_size =
        u32::from_be_bytes([decoded[0], decoded[1], decoded[2], decoded[3]]) as usize;
    if declared_size < 128 || declared_size > decoded.len() {
        return Err(format!(
            "ICC header profile size ({declared_size}) is invalid for {}-byte stream",
            decoded.len()
        ));
    }
    if &decoded[36..40] != b"acsp" {
        return Err(
            "ICC profile header is missing required 'acsp' signature at offset 36".to_owned(),
        );
    }
    let space = match &decoded[16..20] {
        b"RGB " => IccColorSpace::Rgb,
        b"CMYK" => IccColorSpace::Cmyk,
        b"GRAY" => IccColorSpace::Gray,
        other => {
            let tag = String::from_utf8_lossy(other);
            return Err(format!(
                "ICC profile color space '{tag}' is not supported for PDF/A-2u OutputIntent (expected RGB, CMYK, or GRAY)"
            ));
        }
    };
    if let Ok(Object::Int(n)) = doc.lookup(stream_dict, "N")
        && n != space.expected_components()
    {
        return Err(format!(
            "ICC profile stream /N {n} does not match ICC {} color space ({} components)",
            space.label(),
            space.expected_components()
        ));
    }
    Ok(space)
}

#[derive(Default)]
struct DeviceColorUsage {
    rgb: bool,
    cmyk: bool,
    incomplete: Option<String>,
}

fn scan_object_device_color(
    doc: &mut Document<'_>,
    obj: &Object,
    depth: usize,
    usage: &mut DeviceColorUsage,
) {
    if depth > 16 || usage.incomplete.is_some() {
        return;
    }
    let resolved = match doc.resolve(obj) {
        Ok(val) => val,
        Err(err) => {
            usage.incomplete = Some(format!("could not resolve ColorSpace object: {err}"));
            return;
        }
    };
    match resolved {
        Object::Name(name) => match name.as_ref() {
            "DeviceRGB" => usage.rgb = true,
            "DeviceCMYK" => usage.cmyk = true,
            _ => {}
        },
        Object::Array(items) => {
            for item in items.iter() {
                scan_object_device_color(doc, item, depth + 1, usage);
            }
        }
        Object::Dict(dict) => {
            for val in dict.values() {
                scan_object_device_color(doc, val, depth + 1, usage);
            }
        }
        _ => {}
    }
}

fn scan_content_device_color(stream: &[u8], usage: &mut DeviceColorUsage) {
    let mut lexer = Lexer::new(stream, 0);
    lexer.max_tokens = 2_000_000;
    let mut in_inline_dict = false;
    let mut prev_name: Option<String> = None;
    loop {
        match lexer.next() {
            Ok(Some(Token::Name(name))) => {
                if name == "DeviceRGB" {
                    usage.rgb = true;
                } else if name == "DeviceCMYK" {
                    usage.cmyk = true;
                } else if in_inline_dict && prev_name.as_deref() == Some("CS") {
                    if name == "RGB" {
                        usage.rgb = true;
                    } else if name == "CMYK" {
                        usage.cmyk = true;
                    }
                }
                prev_name = Some(name);
            }
            Ok(Some(Token::Keyword(word))) => {
                if !in_inline_dict {
                    match word {
                        b"rg" | b"RG" => usage.rgb = true,
                        b"k" | b"K" => usage.cmyk = true,
                        b"BI" => in_inline_dict = true,
                        _ => {}
                    }
                } else if word == b"ID" {
                    in_inline_dict = false;
                    skip_inline_image_data(&mut lexer);
                }
                prev_name = None;
            }
            Ok(Some(_)) => prev_name = None,
            Ok(None) => break,
            Err(_) => {
                usage.incomplete =
                    Some("content stream color-space scan exceeded lexer limit".to_owned());
                break;
            }
        }
    }
}

fn scan_device_color_spaces(doc: &mut Document<'_>, pages: &[Page]) -> DeviceColorUsage {
    let mut usage = DeviceColorUsage::default();
    let mut visited_xobjs: HashSet<u32> = HashSet::new();
    let mut res_nodes = 0usize;
    let mut resource_queue: Vec<(Dict, usize)> = Vec::new();

    for (idx, page) in pages.iter().enumerate() {
        match page_content_bytes(doc, page) {
            Ok(stream) => scan_content_device_color(&stream, &mut usage),
            Err(reason) => {
                usage.incomplete = Some(format!("page {}: {reason}", idx + 1));
                return usage;
            }
        }
        if usage.incomplete.is_some() {
            return usage;
        }
        resource_queue.push(((*page.resources).clone(), 0));
    }

    while let Some((res_dict, depth)) = resource_queue.pop() {
        res_nodes += 1;
        if res_nodes > MAX_RESOURCE_NODES {
            usage.incomplete = Some(format!(
                "resource traversal exceeded {MAX_RESOURCE_NODES}-node limit during color-space audit"
            ));
            return usage;
        }
        if depth > MAX_XOBJECT_DEPTH {
            usage.incomplete = Some(format!(
                "Form XObject nesting exceeded {MAX_XOBJECT_DEPTH}-level limit during color-space audit"
            ));
            return usage;
        }
        if let Ok(cs_obj) = doc.lookup(&res_dict, "ColorSpace") {
            scan_object_device_color(doc, &cs_obj, 0, &mut usage);
            if usage.incomplete.is_some() {
                return usage;
            }
        }
        if let Ok(xobj_obj) = doc.lookup(&res_dict, "XObject")
            && let Some(xobj_dict) = xobj_obj.as_dict()
        {
            for xval in xobj_dict.values() {
                if let Some(id) = xval.ref_id()
                    && !visited_xobjs.insert(id)
                {
                    continue;
                }
                let Ok(Object::Stream(stream)) = doc.resolve(xval) else {
                    continue;
                };
                let subtype = doc
                    .lookup(&stream.dict, "Subtype")
                    .ok()
                    .and_then(|o| o.as_name().map(str::to_owned));
                match subtype.as_deref() {
                    Some("Image") => {
                        if let Ok(cs) = doc.lookup(&stream.dict, "ColorSpace") {
                            scan_object_device_color(doc, &cs, 0, &mut usage);
                            if usage.incomplete.is_some() {
                                return usage;
                            }
                        }
                    }
                    Some("Form") => {
                        match doc.decode_stream(&stream) {
                            Ok(Ok(bytes)) => scan_content_device_color(&bytes, &mut usage),
                            Ok(Err(msg)) => {
                                usage.incomplete =
                                    Some(format!("Form XObject decode failed: {msg}"));
                                return usage;
                            }
                            Err(err) => {
                                usage.incomplete =
                                    Some(format!("Form XObject budget error: {err}"));
                                return usage;
                            }
                        }
                        if usage.incomplete.is_some() {
                            return usage;
                        }
                        if let Ok(sub_res) = doc.lookup(&stream.dict, "Resources")
                            && let Some(sub_dict) = sub_res.as_dict()
                        {
                            resource_queue.push((sub_dict.clone(), depth + 1));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    usage
}

fn check_output_intents(doc: &mut Document<'_>, catalog: &Dict, pages: &[Page]) -> (bool, String) {
    let Ok(intents) = doc.lookup(catalog, "OutputIntents") else {
        return (
            false,
            "Catalog /OutputIntents could not be resolved.".to_owned(),
        );
    };
    let Some(items) = intents.as_array() else {
        return (
            false,
            "Catalog is missing /OutputIntents array required for PDF/A-2u.".to_owned(),
        );
    };
    let mut profile_space: Option<IccColorSpace> = None;
    let mut profile_errors: Vec<String> = Vec::new();
    for item in items {
        let Ok(resolved) = doc.resolve(item) else {
            continue;
        };
        let Some(dict) = resolved.as_dict() else {
            continue;
        };
        let subtype = doc
            .lookup(dict, "S")
            .ok()
            .and_then(|o| o.as_name().map(str::to_owned));
        if subtype.as_deref() != Some("GTS_PDFA1") {
            continue;
        }
        match doc.lookup(dict, "DestOutputProfile") {
            Ok(Object::Stream(icc)) => match doc.decode_stream(&icc) {
                Ok(Ok(decoded)) => match validate_icc_profile(&decoded, &icc.dict, doc) {
                    Ok(space) => {
                        profile_space = Some(space);
                        break;
                    }
                    Err(reason) => profile_errors.push(reason),
                },
                Ok(Err(msg)) => profile_errors.push(format!("ICC stream decode failed: {msg}")),
                Err(err) => profile_errors.push(format!("ICC stream error: {err}")),
            },
            _ => profile_errors.push("missing /DestOutputProfile stream".to_owned()),
        }
    }
    let Some(space) = profile_space else {
        let detail = if profile_errors.is_empty() {
            "Catalog /OutputIntents has no /GTS_PDFA1 entry with a valid /DestOutputProfile ICC profile."
                .to_owned()
        } else {
            format!(
                "Invalid /GTS_PDFA1 OutputIntent ICC profile: {}.",
                profile_errors.join("; ")
            )
        };
        return (false, detail);
    };

    let usage = scan_device_color_spaces(doc, pages);
    if let Some(reason) = usage.incomplete {
        return (
            false,
            format!("Could not verify color space compatibility with OutputIntent: {reason}."),
        );
    }
    if usage.rgb && space != IccColorSpace::Rgb {
        return (
            false,
            format!(
                "PDF uses DeviceRGB color space but /GTS_PDFA1 OutputIntent ICC profile is {} (expected RGB).",
                space.label()
            ),
        );
    }
    if usage.cmyk && space != IccColorSpace::Cmyk {
        return (
            false,
            format!(
                "PDF uses DeviceCMYK color space but /GTS_PDFA1 OutputIntent ICC profile is {} (expected CMYK).",
                space.label()
            ),
        );
    }
    (
        true,
        format!(
            "Catalog has /OutputIntents with /S /GTS_PDFA1 and valid {} ICC /DestOutputProfile matching device color space usage.",
            space.label()
        ),
    )
}

fn has_permitted_standard_encoding(doc: &mut Document<'_>, fdict: &Dict) -> bool {
    let Ok(enc) = doc.lookup(fdict, "Encoding") else {
        return false;
    };
    let is_standard = |name: &str| {
        matches!(
            name,
            "WinAnsiEncoding" | "MacRomanEncoding" | "MacExpertEncoding"
        )
    };
    match enc {
        Object::Name(name) => is_standard(&name),
        Object::Dict(enc_dict) => {
            let base_ok = doc
                .lookup(&enc_dict, "BaseEncoding")
                .ok()
                .and_then(|o| o.as_name().map(str::to_owned))
                .is_some_and(|name| is_standard(&name));
            let has_differences = enc_dict.contains_key("Differences");
            base_ok && !has_differences
        }
        _ => false,
    }
}

fn is_valid_tounicode_stream(
    doc: &mut Document<'_>,
    fdict: &Dict,
) -> std::result::Result<bool, String> {
    match doc.lookup(fdict, "ToUnicode") {
        Ok(Object::Null) => Ok(false),
        Ok(Object::Stream(stream)) => {
            let decoded = match doc.decode_stream(&stream) {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(msg)) => return Err(format!("decode failed: {msg}")),
                Err(err) => return Err(format!("stream error: {err}")),
            };
            let mut steps = Steps::new(200_000, None);
            let parsed = cmap::parse_cmap(&decoded, &mut steps, 2 << 20)
                .map_err(|err| format!("CMap parse failed: {err}"))?;
            if parsed.is_empty() {
                return Err("empty CMap with no beginbfchar/beginbfrange mappings".to_owned());
            }
            Ok(true)
        }
        Ok(_) => Err("/ToUnicode is not a stream".to_owned()),
        Err(err) => Err(format!("could not resolve /ToUnicode: {err}")),
    }
}

fn check_fonts(doc: &mut Document<'_>, pages: &[Page]) -> (bool, String, bool, String) {
    let mut visited_resources: HashSet<u32> = HashSet::new();
    let mut visited_fonts: HashSet<u32> = HashSet::new();
    let mut total_fonts = 0usize;
    let mut unembedded: Vec<String> = Vec::new();
    let mut missing_to_unicode: Vec<String> = Vec::new();
    let mut truncated = false;

    let mut queue: Vec<Dict> = pages.iter().map(|p| (*p.resources).clone()).collect();
    let mut res_count = 0usize;

    while let Some(resources) = queue.pop() {
        res_count += 1;
        if res_count > MAX_RESOURCE_NODES {
            truncated = true;
            break;
        }
        if let Ok(font_obj) = doc.lookup(&resources, "Font")
            && let Some(font_dict) = font_obj.as_dict()
        {
            for (font_key, font_val) in font_dict {
                if let Some(id) = font_val.ref_id()
                    && !visited_fonts.insert(id)
                {
                    continue;
                }
                let Ok(resolved) = doc.resolve(font_val) else {
                    unembedded.push(format!("{font_key} (unresolvable)"));
                    missing_to_unicode.push(format!("{font_key} (unresolvable)"));
                    continue;
                };
                let Some(fdict) = resolved.as_dict() else {
                    continue;
                };
                total_fonts += 1;
                let base_name = doc
                    .lookup(fdict, "BaseFont")
                    .ok()
                    .and_then(|o| o.as_name().map(str::to_owned))
                    .unwrap_or_else(|| font_key.clone());
                let subtype = doc
                    .lookup(fdict, "Subtype")
                    .ok()
                    .and_then(|o| o.as_name().map(str::to_owned))
                    .unwrap_or_default();

                let embedded = match subtype.as_str() {
                    "Type3" => doc
                        .lookup(fdict, "CharProcs")
                        .ok()
                        .and_then(|o| o.as_dict().map(|_| ()))
                        .is_some(),
                    "Type0" => check_type0_embedded(doc, fdict),
                    _ => check_descriptor_embedded(doc, fdict),
                };
                if !embedded {
                    unembedded.push(base_name.clone());
                }

                let is_simple_font = matches!(subtype.as_str(), "Type1" | "MMType1" | "TrueType");
                match is_valid_tounicode_stream(doc, fdict) {
                    Ok(true) => {}
                    Ok(false) => {
                        if !(is_simple_font && has_permitted_standard_encoding(doc, fdict)) {
                            missing_to_unicode.push(base_name);
                        }
                    }
                    Err(reason) => {
                        missing_to_unicode.push(format!("{base_name} ({reason})"));
                    }
                }
            }
        }

        if let Ok(xobj_obj) = doc.lookup(&resources, "XObject")
            && let Some(xobj_dict) = xobj_obj.as_dict()
        {
            for xval in xobj_dict.values() {
                if let Some(id) = xval.ref_id()
                    && !visited_resources.insert(id)
                {
                    continue;
                }
                if let Ok(Object::Stream(stream)) = doc.resolve(xval)
                    && doc
                        .lookup(&stream.dict, "Subtype")
                        .ok()
                        .and_then(|o| o.as_name().map(str::to_owned))
                        .as_deref()
                        == Some("Form")
                    && let Ok(sub_res) = doc.lookup(&stream.dict, "Resources")
                    && let Some(sub_dict) = sub_res.as_dict()
                {
                    queue.push(sub_dict.clone());
                }
            }
        }
    }

    if truncated {
        let msg = format!(
            "Resource traversal exceeded {MAX_RESOURCE_NODES}-node limit; font compliance audit is incomplete."
        );
        return (false, msg.clone(), false, msg);
    }

    let embed_ok = unembedded.is_empty();
    let embed_msg = if embed_ok {
        format!("All {total_fonts} font(s) have embedded font programs.")
    } else {
        format!(
            "Unembedded font(s) found: {}.",
            unembedded
                .into_iter()
                .take(8)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let tu_ok = missing_to_unicode.is_empty();
    let tu_msg = if tu_ok {
        format!(
            "All {total_fonts} font(s) have valid Unicode mappings (/ToUnicode CMap or permitted standard encoding)."
        )
    } else {
        format!(
            "Font(s) missing valid /ToUnicode CMap: {}.",
            missing_to_unicode
                .into_iter()
                .take(8)
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    (embed_ok, embed_msg, tu_ok, tu_msg)
}

fn check_type0_embedded(doc: &mut Document<'_>, fdict: &Dict) -> bool {
    let Ok(desc_obj) = doc.lookup(fdict, "DescendantFonts") else {
        return false;
    };
    let Some(descendants) = desc_obj.as_array() else {
        return false;
    };
    if descendants.is_empty() {
        return false;
    }
    for desc in descendants {
        let Ok(resolved) = doc.resolve(desc) else {
            return false;
        };
        let Some(cid_dict) = resolved.as_dict() else {
            return false;
        };
        if !check_descriptor_embedded(doc, cid_dict) {
            return false;
        }
    }
    true
}

fn check_descriptor_embedded(doc: &mut Document<'_>, fdict: &Dict) -> bool {
    let Ok(fd_obj) = doc.lookup(fdict, "FontDescriptor") else {
        return false;
    };
    let Some(fd) = fd_obj.as_dict() else {
        return false;
    };
    for key in ["FontFile", "FontFile2", "FontFile3"] {
        if let Ok(Object::Stream(stream)) = doc.lookup(fd, key)
            && !doc.raw_stream_bytes(&stream).is_empty()
        {
            return true;
        }
    }
    false
}

/// Prohibited PDF/A-2 action `/S` subtypes per ISO 19005-2 §6.6.1.
const PROHIBITED_PDFA_ACTIONS: &[&str] = &[
    "Launch",
    "Sound",
    "Movie",
    "ResetForm",
    "ImportData",
    "JavaScript",
    "SetOCGState",
    "Rendition",
    "Trans",
    "GoTo3DView",
];

fn check_no_forbidden_actions(
    doc: &mut Document<'_>,
    catalog: &Dict,
    pages: &[Page],
) -> (bool, String) {
    let mut found: Vec<String> = Vec::new();
    let mut visited: HashSet<u32> = HashSet::new();
    let mut work = 0usize;
    let mut truncated = false;

    // Catalog /Names /JavaScript name tree
    if let Ok(names_obj) = doc.lookup(catalog, "Names")
        && let Some(names) = names_obj.as_dict()
        && let Ok(js_tree) = doc.lookup(names, "JavaScript")
        && !js_tree.is_null()
    {
        found.push("Catalog /Names /JavaScript".to_owned());
    }

    let mut stack: Vec<(String, Object)> = Vec::new();
    for key in ["OpenAction", "AA"] {
        if let Some(val) = catalog.get(key) {
            stack.push((format!("Catalog /{key}"), val.clone()));
        }
    }
    if let Some(outlines) = catalog.get("Outlines") {
        stack.push(("Outlines".to_owned(), outlines.clone()));
    }
    if let Ok(acro_obj) = doc.lookup(catalog, "AcroForm")
        && let Some(acro) = acro_obj.as_dict()
        && let Some(fields) = acro.get("Fields")
    {
        stack.push(("AcroForm /Fields".to_owned(), fields.clone()));
    }
    for (idx, page) in pages.iter().enumerate() {
        if let Some(aa) = page.dict.get("AA") {
            stack.push((format!("Page {} /AA", idx + 1), aa.clone()));
        }
        if let Ok(annots_obj) = doc.lookup(&page.dict, "Annots")
            && let Some(annots) = annots_obj.as_array()
        {
            for (aidx, annot) in annots.iter().enumerate() {
                stack.push((
                    format!("Page {} Annot {}", idx + 1, aidx + 1),
                    annot.clone(),
                ));
            }
        }
    }

    while let Some((loc, obj)) = stack.pop() {
        work += 1;
        if work > MAX_ACTION_NODES {
            truncated = true;
            break;
        }
        if let Some(id) = obj.ref_id()
            && !visited.insert(id)
        {
            continue;
        }
        let Ok(resolved) = doc.resolve(&obj) else {
            continue;
        };
        match resolved {
            Object::Dict(dict) => {
                if let Some(s) = dict.get("S").and_then(Object::as_name)
                    && PROHIBITED_PDFA_ACTIONS.contains(&s)
                {
                    found.push(format!("{loc} (/S /{s})"));
                }
                if dict.contains_key("JS") {
                    found.push(format!("{loc} (/JS)"));
                }
                for key in [
                    "A", "AA", "Next", "First", "Kids", "O", "C", "D", "U", "E", "X", "K", "F",
                    "V", "Fo", "Bl", "PO", "PC", "PV", "PI",
                ] {
                    if let Some(child) = dict.get(key) {
                        stack.push((format!("{loc}/{key}"), child.clone()));
                    }
                }
            }
            Object::Array(items) => {
                for item in items.iter() {
                    stack.push((loc.clone(), item.clone()));
                }
            }
            _ => {}
        }
    }

    if truncated {
        return (
            false,
            format!(
                "Action traversal exceeded {MAX_ACTION_NODES}-node limit; forbidden-action audit is incomplete."
            ),
        );
    }

    if found.is_empty() {
        (true, "No prohibited PDF/A-2 actions detected.".to_owned())
    } else {
        (
            false,
            format!(
                "Forbidden action(s) found: {}.",
                found.into_iter().take(6).collect::<Vec<_>>().join(", ")
            ),
        )
    }
}

fn check_pdfua_xmp(xmp: Option<&str>) -> (bool, String) {
    let Some(xml) = xmp else {
        return (
            false,
            "Catalog is missing readable /Metadata XMP stream.".to_owned(),
        );
    };
    if xmp_property_equals(xml, "pdfuaid:part", "1") {
        (true, "XMP metadata declares pdfuaid:part=1.".to_owned())
    } else {
        (false, "XMP metadata is missing pdfuaid:part=1.".to_owned())
    }
}

fn check_mark_info(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    let Ok(mi) = doc.lookup(catalog, "MarkInfo") else {
        return (false, "Catalog /MarkInfo could not be resolved.".to_owned());
    };
    let Some(dict) = mi.as_dict() else {
        return (
            false,
            "Catalog is missing /MarkInfo << /Marked true >>.".to_owned(),
        );
    };
    if matches!(doc.lookup(dict, "Marked"), Ok(Object::Bool(true))) {
        (true, "Catalog has /MarkInfo << /Marked true >>.".to_owned())
    } else {
        (
            false,
            "Catalog /MarkInfo does not set /Marked true.".to_owned(),
        )
    }
}

fn check_viewer_preferences(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    let Ok(vp) = doc.lookup(catalog, "ViewerPreferences") else {
        return (
            false,
            "Catalog /ViewerPreferences could not be resolved.".to_owned(),
        );
    };
    let Some(dict) = vp.as_dict() else {
        return (
            false,
            "Catalog is missing /ViewerPreferences << /DisplayDocTitle true >>.".to_owned(),
        );
    };
    if matches!(doc.lookup(dict, "DisplayDocTitle"), Ok(Object::Bool(true))) {
        (
            true,
            "Catalog has /ViewerPreferences << /DisplayDocTitle true >>.".to_owned(),
        )
    } else {
        (
            false,
            "Catalog /ViewerPreferences does not set /DisplayDocTitle true.".to_owned(),
        )
    }
}

fn check_catalog_lang(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    match doc.lookup(catalog, "Lang") {
        Ok(Object::Str(bytes)) => {
            let lang = text_string(&bytes);
            if !lang.trim().is_empty() {
                (true, format!("Catalog sets /Lang ({}).", lang.trim()))
            } else {
                (false, "Catalog /Lang is empty.".to_owned())
            }
        }
        _ => (false, "Catalog is missing /Lang entry.".to_owned()),
    }
}

fn check_xmp_title(xmp: Option<&str>) -> (bool, String) {
    let Some(xml) = xmp else {
        return (
            false,
            "XMP metadata stream is missing; cannot verify dc:title.".to_owned(),
        );
    };
    let Some(title) = extract_xmp_element_text(xml, "dc:title") else {
        return (false, "XMP metadata is missing <dc:title>.".to_owned());
    };
    if title.trim().is_empty() {
        (false, "XMP <dc:title> is empty.".to_owned())
    } else {
        (
            true,
            format!(
                "XMP metadata contains non-empty dc:title ({}).",
                title.trim()
            ),
        )
    }
}

fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let Some(semi) = rest.find(';') else {
            out.push('&');
            break;
        };
        let entity = &rest[..semi];
        rest = &rest[semi + 1..];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with('#') => {
                let code = if let Some(hex) = entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    entity[1..].parse::<u32>().ok()
                };
                if let Some(ch) = code.and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
    }
    out.push_str(rest);
    out
}

/// Scans an XML tag starting at `<` (returns bytes consumed past `>`),
/// respecting single- and double-quoted attribute values.
fn scan_xml_tag(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    let mut i = 1usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(&s[..=i]),
            None => {}
        }
        i += 1;
    }
    None
}

/// Extracts decoded text inside the first well-formed `<target>...</target>`
/// element in `xml`, ignoring XML comments (`<!-- ... -->`), processing
/// instructions (`<?...?>`), and CDATA outside the element.
fn extract_xmp_element_text(xml: &str, target: &str) -> Option<String> {
    let mut rest = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut target_depth = 0usize;
    let mut collected = String::new();
    let mut first_empty = false;

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->")?;
            rest = &after[end + 3..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("<?") {
            let end = after.find("?>")?;
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after.find("]]>")?;
            if target_depth > 0 {
                collected.push_str(&after[..end]);
            }
            rest = &after[end + 3..];
            continue;
        }
        if rest.starts_with('<') {
            let tag = scan_xml_tag(rest)?;
            rest = &rest[tag.len()..];
            let inner = tag[1..tag.len() - 1].trim();
            if let Some(close_name) = inner.strip_prefix('/') {
                let name = close_name.trim();
                if target_depth > 0 && name == target {
                    target_depth -= 1;
                    if target_depth == 0 {
                        let decoded = decode_xml_entities(&collected);
                        if !decoded.trim().is_empty() {
                            return Some(decoded);
                        }
                        first_empty = true;
                        collected.clear();
                    }
                }
            } else {
                let self_closing = inner.ends_with('/');
                let name = inner
                    .trim_end_matches('/')
                    .split(|c: char| c.is_ascii_whitespace())
                    .next()
                    .unwrap_or("");
                if name == target {
                    if self_closing {
                        first_empty = true;
                    } else {
                        target_depth += 1;
                    }
                }
            }
            continue;
        }
        let next_lt = rest.find('<').unwrap_or(rest.len());
        if target_depth > 0 {
            collected.push_str(&rest[..next_lt]);
        }
        rest = &rest[next_lt..];
    }

    first_empty.then(String::new)
}

fn check_struct_tree_root(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    let Ok(root_obj) = doc.lookup(catalog, "StructTreeRoot") else {
        return (
            false,
            "Catalog /StructTreeRoot could not be resolved.".to_owned(),
        );
    };
    let Some(root) = root_obj.as_dict() else {
        return (
            false,
            "Catalog is missing /StructTreeRoot dictionary.".to_owned(),
        );
    };
    match doc.lookup(root, "ParentTree") {
        Ok(pt) if pt.as_dict().is_some() => (
            true,
            "Catalog contains /StructTreeRoot with /ParentTree.".to_owned(),
        ),
        _ => (
            false,
            "/StructTreeRoot is missing /ParentTree dictionary.".to_owned(),
        ),
    }
}

fn load_role_map(doc: &mut Document<'_>, root: &Dict) -> Vec<(String, String)> {
    let mut role_map: Vec<(String, String)> = Vec::new();
    if let Ok(rm_obj) = doc.lookup(root, "RoleMap")
        && let Some(rm) = rm_obj.as_dict()
    {
        for (k, v) in rm {
            if let Some(target) = v.as_name() {
                if let Some(entry) = role_map.iter_mut().find(|(ek, _)| ek == k) {
                    entry.1 = target.to_owned();
                } else {
                    role_map.push((k.clone(), target.to_owned()));
                }
            }
        }
    }
    role_map
}

fn resolve_role<'a>(role_map: &'a [(String, String)], tag: &'a str) -> &'a str {
    let mut current = tag;
    for _ in 0..8 {
        match role_map.iter().find(|(k, _)| k == current) {
            Some((_, next)) if next != current => current = next.as_str(),
            _ => break,
        }
    }
    current
}

fn numbered_heading_level(tag: &str) -> Option<u8> {
    match tag {
        "H1" => Some(1),
        "H2" => Some(2),
        "H3" => Some(3),
        "H4" => Some(4),
        "H5" => Some(5),
        "H6" => Some(6),
        _ => None,
    }
}

fn check_heading_hierarchy(doc: &mut Document<'_>, catalog: &Dict) -> (bool, String) {
    let Ok(root_obj) = doc.lookup(catalog, "StructTreeRoot") else {
        return (
            false,
            "Missing /StructTreeRoot; cannot verify heading hierarchy.".to_owned(),
        );
    };
    let Some(root) = root_obj.as_dict() else {
        return (
            false,
            "Missing /StructTreeRoot; cannot verify heading hierarchy.".to_owned(),
        );
    };
    let role_map = load_role_map(doc, root);
    let mut prev_level: Option<u8> = None;
    let mut heading_count = 0usize;
    let mut skips: Vec<String> = Vec::new();
    let mut visited: HashSet<u32> = HashSet::new();
    let mut nodes = 0usize;
    let mut truncated = false;
    let mut stack: Vec<Object> = root.get("K").cloned().into_iter().collect();

    while let Some(item) = stack.pop() {
        nodes += 1;
        if nodes > MAX_STRUCT_NODES {
            truncated = true;
            break;
        }
        if let Some(id) = item.ref_id()
            && !visited.insert(id)
        {
            continue;
        }
        let Ok(resolved) = doc.resolve(&item) else {
            continue;
        };
        match resolved {
            Object::Array(kids) => {
                for kid in kids.iter().rev() {
                    stack.push(kid.clone());
                }
            }
            Object::Dict(dict) => {
                if let Some(tag) = dict.get("S").and_then(Object::as_name) {
                    let mapped = resolve_role(&role_map, tag);
                    if let Some(level) = numbered_heading_level(mapped) {
                        heading_count += 1;
                        if let Some(prev) = prev_level {
                            if level > prev + 1 {
                                skips.push(format!("H{prev} -> H{level}"));
                            }
                        } else if level > 1 {
                            skips.push(format!("first heading is H{level} (expected H1)"));
                        }
                        prev_level = Some(level);
                    }
                }
                if let Some(k) = dict.get("K") {
                    stack.push(k.clone());
                }
            }
            _ => {}
        }
    }

    if truncated {
        return (
            false,
            format!(
                "Structure tree exceeded {MAX_STRUCT_NODES}-node limit; heading hierarchy audit is incomplete."
            ),
        );
    }

    if skips.is_empty() {
        (
            true,
            format!("Heading hierarchy is sequential across {heading_count} numbered heading(s)."),
        )
    } else {
        (
            false,
            format!(
                "Invalid heading hierarchy (PDF/UA-1 checkpoints 14-002/14-003): {}.",
                skips.into_iter().take(6).collect::<Vec<_>>().join(", ")
            ),
        )
    }
}

#[derive(Clone, Copy)]
struct McFrame {
    is_artifact: bool,
    is_figure: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FigureMcid {
    pg: Option<u32>,
    stm: Option<u32>,
    mcid: i64,
}

#[derive(Clone, Copy)]
enum StreamScope {
    Page,
    Form(Option<u32>),
}

#[derive(Default)]
struct FigureScanState {
    active_forms: Vec<u32>,
    visited_forms: HashSet<(u32, Option<u32>, bool, bool)>,
    untagged: Vec<String>,
    incomplete: Option<String>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "content stream image audit needs document, page id, stream scope, figure mcids, recursion state, and results"
)]
fn scan_stream_untagged_images(
    doc: &mut Document<'_>,
    stream: &[u8],
    resources: &Dict,
    page_idx: usize,
    page_obj_id: Option<u32>,
    stream_scope: StreamScope,
    figure_mcids: &HashSet<FigureMcid>,
    initial_artifact: bool,
    initial_figure: bool,
    depth: usize,
    state: &mut FigureScanState,
) {
    if depth > MAX_XOBJECT_DEPTH {
        state.incomplete.get_or_insert_with(|| {
            format!(
                "Form XObject nesting exceeded {MAX_XOBJECT_DEPTH}-level limit during /Figure audit"
            )
        });
        return;
    }
    let max_depth = doc.max_depth();
    let mut parser = Parser::new(stream, 0, max_depth);
    parser.lexer.max_tokens = 2_000_000;
    let mut operands: Vec<Object> = Vec::new();
    let mut in_inline_dict = false;
    let mut mc_stack: Vec<McFrame> = Vec::new();

    let props_dict = doc
        .lookup(resources, "Properties")
        .ok()
        .and_then(|o| o.as_dict().cloned());
    let xobj_dict = doc
        .lookup(resources, "XObject")
        .ok()
        .and_then(|o| o.as_dict().cloned());

    let extract_mcid = |doc: &mut Document<'_>, obj: &Object| -> Option<i64> {
        match obj {
            Object::Dict(d) => doc.lookup(d, "MCID").ok().and_then(|v| v.as_i64()),
            Object::Name(name) => props_dict
                .as_ref()
                .and_then(|p| p.get(name.as_ref()))
                .and_then(|entry| doc.resolve(entry).ok())
                .and_then(|o| o.as_dict().cloned())
                .and_then(|d| doc.lookup(&d, "MCID").ok())
                .and_then(|v| v.as_i64()),
            _ => None,
        }
    };

    loop {
        let token = match parser.lexer.next() {
            Ok(Some(tok)) => tok,
            Ok(None) | Err(_) => break,
        };
        if in_inline_dict {
            if matches!(token, Token::Keyword(b"ID")) {
                in_inline_dict = false;
                skip_inline_image_data(&mut parser.lexer);
            }
            continue;
        }
        let Token::Keyword(op) = token else {
            if let Ok(obj) = parser.object_from(token, 0)
                && operands.len() < 256
            {
                operands.push(obj);
            }
            continue;
        };
        match op {
            b"BMC" => {
                let tag = operands.first().and_then(Object::as_name).unwrap_or("");
                // BMC carries no property dictionary and cannot reference a /StructTreeRoot /MCID.
                mc_stack.push(McFrame {
                    is_artifact: tag == "Artifact",
                    is_figure: false,
                });
            }
            b"BDC" => {
                let tag = operands.first().and_then(Object::as_name).unwrap_or("");
                let mcid = operands.get(1).and_then(|o| extract_mcid(doc, o));
                let mcid_in_fig = mcid.is_some_and(|m| match stream_scope {
                    StreamScope::Page => {
                        figure_mcids.contains(&FigureMcid {
                            pg: page_obj_id,
                            stm: None,
                            mcid: m,
                        }) || figure_mcids.contains(&FigureMcid {
                            pg: None,
                            stm: None,
                            mcid: m,
                        })
                    }
                    StreamScope::Form(Some(stm_id)) => {
                        figure_mcids.contains(&FigureMcid {
                            pg: page_obj_id,
                            stm: Some(stm_id),
                            mcid: m,
                        }) || figure_mcids.contains(&FigureMcid {
                            pg: None,
                            stm: Some(stm_id),
                            mcid: m,
                        })
                    }
                    StreamScope::Form(None) => false,
                });
                mc_stack.push(McFrame {
                    is_artifact: tag == "Artifact",
                    is_figure: mcid_in_fig,
                });
            }
            b"EMC" => {
                mc_stack.pop();
            }
            b"BI" => {
                let in_artifact = initial_artifact || mc_stack.iter().any(|f| f.is_artifact);
                let in_figure = initial_figure || mc_stack.iter().any(|f| f.is_figure);
                if !in_artifact && !in_figure {
                    state
                        .untagged
                        .push(format!("page {} inline image", page_idx + 1));
                }
                in_inline_dict = true;
            }
            b"Do" => {
                if let Some(name) = operands.last().and_then(Object::as_name)
                    && let Some(xobj_ref) = xobj_dict.as_ref().and_then(|d| d.get(name))
                {
                    let in_artifact = initial_artifact || mc_stack.iter().any(|f| f.is_artifact);
                    let in_figure = initial_figure || mc_stack.iter().any(|f| f.is_figure);
                    let ref_id = xobj_ref.ref_id();
                    if let Ok(Object::Stream(xstream)) = doc.resolve(xobj_ref) {
                        let subtype = doc
                            .lookup(&xstream.dict, "Subtype")
                            .ok()
                            .and_then(|o| o.as_name().map(str::to_owned));
                        match subtype.as_deref() {
                            Some("Image") => {
                                if !in_artifact && !in_figure {
                                    state
                                        .untagged
                                        .push(format!("page {} image /{name}", page_idx + 1));
                                }
                            }
                            Some("Form") => {
                                let cyclic =
                                    ref_id.is_some_and(|id| state.active_forms.contains(&id));
                                let already_visited = ref_id.is_some_and(|id| {
                                    state.visited_forms.contains(&(
                                        id,
                                        page_obj_id,
                                        in_artifact,
                                        in_figure,
                                    ))
                                });
                                if !cyclic && !already_visited {
                                    if state.visited_forms.len() >= MAX_RESOURCE_NODES {
                                        state.incomplete.get_or_insert_with(|| {
                                            format!(
                                                "Form XObject traversal exceeded {MAX_RESOURCE_NODES}-node limit during /Figure audit"
                                            )
                                        });
                                    } else {
                                        if let Some(id) = ref_id {
                                            state.visited_forms.insert((
                                                id,
                                                page_obj_id,
                                                in_artifact,
                                                in_figure,
                                            ));
                                        }
                                        if let Ok(Ok(form_bytes)) = doc.decode_stream(&xstream) {
                                            let sub_res = doc
                                                .lookup(&xstream.dict, "Resources")
                                                .ok()
                                                .and_then(|o| o.as_dict().cloned())
                                                .unwrap_or_else(|| resources.clone());
                                            if let Some(id) = ref_id {
                                                state.active_forms.push(id);
                                            }
                                            scan_stream_untagged_images(
                                                doc,
                                                &form_bytes,
                                                &sub_res,
                                                page_idx,
                                                page_obj_id,
                                                StreamScope::Form(ref_id),
                                                figure_mcids,
                                                in_artifact,
                                                in_figure,
                                                depth + 1,
                                                state,
                                            );
                                            if ref_id.is_some() {
                                                state.active_forms.pop();
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        operands.clear();
    }
}

fn check_figure_alt(doc: &mut Document<'_>, catalog: &Dict, pages: &[Page]) -> (bool, String) {
    let Ok(root_obj) = doc.lookup(catalog, "StructTreeRoot") else {
        return (
            false,
            "Missing /StructTreeRoot; cannot verify Figure /Alt text.".to_owned(),
        );
    };
    let Some(root) = root_obj.as_dict() else {
        return (
            false,
            "Missing /StructTreeRoot; cannot verify Figure /Alt text.".to_owned(),
        );
    };
    let role_map = load_role_map(doc, root);

    let mut figure_count = 0usize;
    let mut missing_alt = 0usize;
    let mut figure_mcids: HashSet<FigureMcid> = HashSet::new();
    let mut visited: HashSet<u32> = HashSet::new();
    let mut nodes = 0usize;
    let mut truncated = false;
    let mut stack: Vec<(Object, bool, Option<u32>)> = root
        .get("K")
        .cloned()
        .into_iter()
        .map(|k| (k, false, None))
        .collect();

    while let Some((item, in_figure, inherited_pg)) = stack.pop() {
        nodes += 1;
        if nodes > MAX_STRUCT_NODES {
            truncated = true;
            break;
        }
        if let Some(id) = item.ref_id()
            && !visited.insert(id)
        {
            continue;
        }
        let Ok(resolved) = doc.resolve(&item) else {
            continue;
        };
        match resolved {
            Object::Int(mcid) if in_figure => {
                figure_mcids.insert(FigureMcid {
                    pg: inherited_pg,
                    stm: None,
                    mcid,
                });
            }
            Object::Array(kids) => {
                for kid in kids.iter().rev() {
                    stack.push((kid.clone(), in_figure, inherited_pg));
                }
            }
            Object::Dict(dict) => {
                if dict.get("Type").and_then(Object::as_name) == Some("MCR") {
                    if in_figure && let Some(mcid) = dict.get("MCID").and_then(Object::as_i64) {
                        let pg = dict.get("Pg").and_then(Object::ref_id).or(inherited_pg);
                        let stm = dict.get("Stm").and_then(Object::ref_id);
                        figure_mcids.insert(FigureMcid { pg, stm, mcid });
                    }
                    continue;
                }
                let pg = dict.get("Pg").and_then(Object::ref_id).or(inherited_pg);
                let mut child_in_figure = in_figure;
                if let Some(tag) = dict.get("S").and_then(Object::as_name) {
                    let mapped = resolve_role(&role_map, tag);
                    if mapped == "Figure" {
                        figure_count += 1;
                        child_in_figure = true;
                        let has_alt = has_non_empty_pdf_string(doc, &dict, "Alt")
                            || has_non_empty_pdf_string(doc, &dict, "ActualText");
                        if !has_alt {
                            missing_alt += 1;
                        }
                    }
                }
                if let Some(k) = dict.get("K") {
                    stack.push((k.clone(), child_in_figure, pg));
                }
            }
            _ => {}
        }
    }

    if truncated {
        return (
            false,
            format!(
                "Structure tree exceeded {MAX_STRUCT_NODES}-node limit; /Figure /Alt audit is incomplete."
            ),
        );
    }

    let mut scan_state = FigureScanState::default();
    for (page_idx, page) in pages.iter().enumerate() {
        let Ok(stream) = page_content_bytes(doc, page) else {
            continue;
        };
        scan_stream_untagged_images(
            doc,
            &stream,
            &page.resources,
            page_idx,
            page.id,
            StreamScope::Page,
            &figure_mcids,
            false,
            false,
            0,
            &mut scan_state,
        );
    }

    if let Some(reason) = scan_state.incomplete {
        return (
            false,
            format!("{reason}; /Figure /Alt audit is incomplete."),
        );
    }

    if !scan_state.untagged.is_empty() {
        let shown = scan_state
            .untagged
            .into_iter()
            .take(6)
            .collect::<Vec<_>>()
            .join(", ");
        let detail = if missing_alt > 0 {
            format!(
                "{missing_alt} of {figure_count} /Figure structure element(s) are missing /Alt text, and visible content image(s) lack a /Figure tag: {shown}."
            )
        } else {
            format!("Visible content image(s) lack a /Figure structure tag and /Alt text: {shown}.")
        };
        return (false, detail);
    }

    if missing_alt == 0 {
        if figure_count == 0 {
            (true, "No /Figure structure elements found.".to_owned())
        } else {
            (
                true,
                format!(
                    "All {figure_count} /Figure structure element(s) have non-empty /Alt text."
                ),
            )
        }
    } else {
        (
            false,
            format!(
                "{missing_alt} of {figure_count} /Figure structure element(s) are missing non-empty /Alt text."
            ),
        )
    }
}

fn has_non_empty_pdf_string(doc: &mut Document<'_>, dict: &Dict, key: &str) -> bool {
    match doc.lookup(dict, key) {
        Ok(Object::Str(bytes)) => !text_string(&bytes).trim().is_empty(),
        _ => false,
    }
}

fn check_link_annotations(doc: &mut Document<'_>, pages: &[Page]) -> (bool, String) {
    let mut total_links = 0usize;
    let mut bad_links: Vec<String> = Vec::new();
    for (page_idx, page) in pages.iter().enumerate() {
        let Ok(annots_obj) = doc.lookup(&page.dict, "Annots") else {
            continue;
        };
        let Some(annots) = annots_obj.as_array() else {
            continue;
        };
        for (aidx, annot) in annots.iter().enumerate() {
            let Ok(resolved) = doc.resolve(annot) else {
                continue;
            };
            let Some(dict) = resolved.as_dict() else {
                continue;
            };
            let is_link = doc
                .lookup(dict, "Subtype")
                .ok()
                .and_then(|o| o.as_name().map(str::to_owned))
                .as_deref()
                == Some("Link");
            if !is_link {
                continue;
            }
            total_links += 1;
            let has_contents = has_non_empty_pdf_string(doc, dict, "Contents");
            let has_struct_parent = matches!(doc.lookup(dict, "StructParent"), Ok(Object::Int(_)));
            if !has_contents || !has_struct_parent {
                let mut missing = Vec::new();
                if !has_contents {
                    missing.push("/Contents");
                }
                if !has_struct_parent {
                    missing.push("/StructParent");
                }
                bad_links.push(format!(
                    "page {} link {} missing {}",
                    page_idx + 1,
                    aidx + 1,
                    missing.join(" and ")
                ));
            }
        }
    }
    if bad_links.is_empty() {
        (
            true,
            format!("All {total_links} /Link annotation(s) have /Contents and /StructParent."),
        )
    } else {
        (
            false,
            format!(
                "Non-compliant /Link annotation(s): {}.",
                bad_links.into_iter().take(6).collect::<Vec<_>>().join("; ")
            ),
        )
    }
}

fn check_page_tabs(doc: &mut Document<'_>, pages: &[Page]) -> (bool, String) {
    let mut annotated_pages = 0usize;
    let mut bad_pages: Vec<String> = Vec::new();
    for (page_idx, page) in pages.iter().enumerate() {
        let Ok(annots_obj) = doc.lookup(&page.dict, "Annots") else {
            continue;
        };
        let Some(annots) = annots_obj.as_array() else {
            continue;
        };
        if annots.is_empty() {
            continue;
        }
        annotated_pages += 1;
        let tabs_s = doc
            .lookup(&page.dict, "Tabs")
            .ok()
            .and_then(|o| o.as_name().map(str::to_owned))
            .as_deref()
            == Some("S");
        if !tabs_s {
            bad_pages.push(format!("page {}", page_idx + 1));
        }
    }
    if bad_pages.is_empty() {
        (
            true,
            format!("All {annotated_pages} annotated page(s) set /Tabs /S."),
        )
    } else {
        (
            false,
            format!(
                "Page(s) with /Annots missing required /Tabs /S: {}.",
                bad_pages.into_iter().take(6).collect::<Vec<_>>().join(", ")
            ),
        )
    }
}

fn skip_inline_image_data(lexer: &mut Lexer<'_>) {
    let data = lexer.data;
    let mut position = lexer.pos + 1;
    while position + 2 <= data.len() {
        if data.get(position - 1).is_some_and(|&b| is_white(b))
            && data.get(position..).is_some_and(|s| s.starts_with(b"EI"))
            && data
                .get(position + 2)
                .is_none_or(|&b| is_white(b) || is_delimiter(b))
        {
            lexer.pos = position + 2;
            return;
        }
        position += 1;
    }
    lexer.pos = data.len();
}

fn check_balanced_marked_content(doc: &mut Document<'_>, pages: &[Page]) -> (bool, String) {
    let mut issues: Vec<String> = Vec::new();
    for (page_idx, page) in pages.iter().enumerate() {
        let streams = match page_content_bytes(doc, page) {
            Ok(bytes) => bytes,
            Err(reason) => {
                issues.push(format!("page {}: {reason}", page_idx + 1));
                continue;
            }
        };
        let mut depth: isize = 0;
        let mut underflow = false;
        let mut untagged_op: Option<String> = None;
        let mut in_inline_dict = false;
        let mut lexer = Lexer::new(&streams, 0);
        lexer.max_tokens = 2_000_000;
        loop {
            match lexer.next() {
                Ok(Some(Token::Keyword(word))) => {
                    if in_inline_dict {
                        if word == b"ID" {
                            in_inline_dict = false;
                            skip_inline_image_data(&mut lexer);
                        }
                        continue;
                    }
                    match word {
                        b"BMC" | b"BDC" => depth += 1,
                        b"EMC" => {
                            depth -= 1;
                            if depth < 0 {
                                underflow = true;
                                break;
                            }
                        }
                        b"BI" => {
                            if depth == 0 && untagged_op.is_none() {
                                untagged_op = Some("BI".to_owned());
                            }
                            in_inline_dict = true;
                        }
                        b"Tj" | b"TJ" | b"'" | b"\"" | b"S" | b"s" | b"f" | b"F" | b"f*" | b"B"
                        | b"B*" | b"b" | b"b*" | b"Do" | b"sh"
                            if depth == 0 && untagged_op.is_none() =>
                        {
                            untagged_op = Some(String::from_utf8_lossy(word).into_owned());
                        }
                        _ => {}
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => {
                    issues.push(format!(
                        "page {}: content stream tokenization exceeded limit",
                        page_idx + 1
                    ));
                    break;
                }
            }
        }
        if underflow {
            issues.push(format!(
                "page {}: unmatched EMC (closed without matching BDC/BMC)",
                page_idx + 1
            ));
        } else if depth != 0 {
            issues.push(format!(
                "page {}: {depth} unclosed BDC/BMC sequence(s)",
                page_idx + 1
            ));
        }
        if let Some(op) = untagged_op {
            issues.push(format!(
                "page {}: untagged content operator '{op}' outside BDC/BMC or /Artifact sequence",
                page_idx + 1
            ));
        }
    }

    if issues.is_empty() {
        (
            true,
            format!(
                "Marked-content BDC/BMC/EMC operators are balanced and cover all page content across {} page(s).",
                pages.len()
            ),
        )
    } else {
        (
            false,
            format!(
                "Marked-content/tagging issue(s): {}.",
                issues.into_iter().take(6).collect::<Vec<_>>().join("; ")
            ),
        )
    }
}

fn page_content_bytes(doc: &mut Document<'_>, page: &Page) -> std::result::Result<Vec<u8>, String> {
    let contents = match doc.lookup(&page.dict, "Contents") {
        Ok(obj) => obj,
        Err(err) => return Err(format!("could not resolve /Contents: {err}")),
    };
    let mut out = Vec::new();
    match contents {
        Object::Null => {}
        Object::Stream(stream) => match doc.decode_stream(&stream) {
            Ok(Ok(data)) => out.extend_from_slice(&data),
            Ok(Err(msg)) => return Err(format!("stream decode failed: {msg}")),
            Err(err) => return Err(format!("stream budget error: {err}")),
        },
        Object::Array(items) => {
            for item in items.iter() {
                let Ok(Object::Stream(stream)) = doc.resolve(item) else {
                    continue;
                };
                match doc.decode_stream(&stream) {
                    Ok(Ok(data)) => {
                        out.extend_from_slice(&data);
                        out.push(b'\n');
                    }
                    Ok(Err(msg)) => return Err(format!("stream decode failed: {msg}")),
                    Err(err) => return Err(format!("stream budget error: {err}")),
                }
            }
        }
        _ => {}
    }
    Ok(out)
}

/// Extracted text, metadata, annotations, structure-tree strings, and embedded
/// images from a PDF, used by `weavon redact --verify` to audit that zero
/// sensitive tokens or forbidden metadata survive in any PDF layer.
#[derive(Debug, Default)]
pub struct PdfAuditSurface {
    /// Total number of pages in the PDF.
    pub page_count: usize,
    /// Per-page extracted text layers `(1-based page, text)`, including artifact runs.
    pub page_texts: Vec<(usize, String)>,
    /// Per-page and Form XObject decoded text operands (never raw PDF operator keywords).
    pub raw_stream_texts: Vec<(usize, String)>,
    /// `/ActualText` entries `(location, value)` from content streams, `/Properties`, and structure tree.
    pub actual_texts: Vec<(String, String)>,
    /// `/Alt` and `/E` entries `(location, value)` from content streams, `/Properties`, and structure tree.
    pub alt_texts: Vec<(String, String)>,
    /// `/Info` dictionary string entries `(key, value)`.
    pub info_entries: Vec<(String, String)>,
    /// Raw XMP metadata XML from Catalog `/Metadata`, if present.
    pub xmp_metadata: Option<String>,
    /// Additional XMP metadata streams `(location, xml)` found on Image or Form XObjects.
    pub extra_xmp: Vec<(String, String)>,
    /// Link annotation `/URI` and `/Contents` entries `(location, value)`.
    pub link_uris: Vec<(String, String)>,
    /// Raw embedded JPEG streams `(location, bytes)` found in page and nested Form XObjects.
    pub embedded_jpegs: Vec<(String, Vec<u8>)>,
    /// Non-empty whenever any part of the PDF audit was truncated, undecodable, or hit a budget/limit.
    pub incomplete_reasons: Vec<String>,
}

fn join_interpreted_runs(runs: &[TextRun]) -> String {
    let mut out = String::new();
    let mut prev: Option<&TextRun> = None;
    for run in runs {
        if let Some(p) = prev {
            let size = p.font_size.max(run.font_size).max(1.0);
            let same_line = (p.y - run.y).abs() <= 0.35 * size;
            if !same_line {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            } else {
                let gap = run.x - p.end_x;
                if gap > 0.18 * size
                    && !out.ends_with(char::is_whitespace)
                    && !run.text.starts_with(char::is_whitespace)
                {
                    out.push(' ');
                }
            }
        }
        out.push_str(&run.text);
        prev = Some(run);
    }
    out
}

fn collect_marked_dict_strings(
    doc: &mut Document<'_>,
    dict: &Dict,
    loc_prefix: &str,
    surface: &mut PdfAuditSurface,
) {
    if let Ok(Object::Str(raw)) = doc.lookup(dict, "ActualText") {
        let text = text_string(&raw);
        if !text.is_empty() {
            surface
                .actual_texts
                .push((format!("{loc_prefix}:ActualText"), text));
        }
    }
    if let Ok(Object::Str(raw)) = doc.lookup(dict, "Alt") {
        let text = text_string(&raw);
        if !text.is_empty() {
            surface.alt_texts.push((format!("{loc_prefix}:Alt"), text));
        }
    }
    if let Ok(Object::Str(raw)) = doc.lookup(dict, "E") {
        let text = text_string(&raw);
        if !text.is_empty() {
            surface.alt_texts.push((format!("{loc_prefix}:E"), text));
        }
    }
}

/// Scans a decoded content stream (page or Form XObject) and extracts ONLY decoded
/// text operands (`Tj`, `TJ`, `'`, `"`) and `/ActualText`/`/Alt`/`/E` property
/// dictionary strings — never raw PDF operator keywords such as `BT`, `ET`, or `Tf`.
fn scan_audit_content_stream(
    doc: &mut Document<'_>,
    stream: &[u8],
    loc_prefix: &str,
    surface: &mut PdfAuditSurface,
) -> String {
    let mut text_out = String::new();
    let max_depth = doc.max_depth();
    let mut parser = Parser::new(stream, 0, max_depth);
    parser.lexer.max_tokens = 2_000_000;
    let mut operands: Vec<Object> = Vec::new();
    let mut in_inline_dict = false;

    loop {
        let token = match parser.lexer.next() {
            Ok(Some(tok)) => tok,
            Ok(None) => break,
            Err(err) => {
                surface.incomplete_reasons.push(format!(
                    "{loc_prefix}: content stream tokenization failed or exceeded limit: {err}"
                ));
                break;
            }
        };
        if in_inline_dict {
            if matches!(token, Token::Keyword(b"ID")) {
                in_inline_dict = false;
                skip_inline_image_data(&mut parser.lexer);
            }
            continue;
        }
        let Token::Keyword(op) = token else {
            match parser.object_from(token, 0) {
                Ok(obj) => {
                    if operands.len() < 256 {
                        operands.push(obj);
                    }
                }
                Err(err) => {
                    surface.incomplete_reasons.push(format!(
                        "{loc_prefix}: content stream operand parse failed: {err}"
                    ));
                    break;
                }
            }
            continue;
        };
        match op {
            b"BI" => {
                in_inline_dict = true;
            }
            b"Tj" => {
                if let Some(bytes) = operands.last().and_then(Object::as_bytes) {
                    text_out.push_str(&text_string(bytes));
                }
            }
            b"'" | b"\"" => {
                if !text_out.is_empty() && !text_out.ends_with('\n') {
                    text_out.push('\n');
                }
                if let Some(bytes) = operands.last().and_then(Object::as_bytes) {
                    text_out.push_str(&text_string(bytes));
                }
            }
            b"TJ" => {
                if let Some(items) = operands.last().and_then(Object::as_array) {
                    for item in items.iter() {
                        match item {
                            Object::Str(bytes) => text_out.push_str(&text_string(bytes)),
                            other => {
                                if let Some(adj) = other.as_f64()
                                    && adj < -180.0
                                    && !text_out.is_empty()
                                    && !text_out.ends_with(char::is_whitespace)
                                {
                                    text_out.push(' ');
                                }
                            }
                        }
                    }
                }
            }
            b"Td" | b"TD" | b"Tm" | b"T*" | b"ET" => {
                if !text_out.is_empty() && !text_out.ends_with('\n') {
                    text_out.push('\n');
                }
            }
            b"BDC" | b"DP" => {
                if let Some(Object::Dict(dict)) = operands.get(1) {
                    collect_marked_dict_strings(doc, dict, loc_prefix, surface);
                }
            }
            _ => {}
        }
        operands.clear();
    }
    text_out
}

fn extract_stream_xmp(
    doc: &mut Document<'_>,
    dict: &Dict,
    loc: &str,
    surface: &mut PdfAuditSurface,
) {
    let meta_obj = match doc.lookup(dict, "Metadata") {
        Ok(Object::Null) => return,
        Ok(obj) => obj,
        Err(err) => {
            surface
                .incomplete_reasons
                .push(format!("{loc}: could not resolve /Metadata: {err}"));
            return;
        }
    };
    let Object::Stream(stream) = meta_obj else {
        return;
    };
    let decoded = match doc.decode_stream(&stream) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(msg)) => {
            surface
                .incomplete_reasons
                .push(format!("{loc}: /Metadata stream decode failed: {msg}"));
            return;
        }
        Err(err) => {
            surface
                .incomplete_reasons
                .push(format!("{loc}: /Metadata stream budget error: {err}"));
            return;
        }
    };
    match decode_xmp_text(&decoded) {
        Some(xml) if !xml.is_empty() => surface.extra_xmp.push((loc.to_owned(), xml)),
        Some(_) => {}
        None => surface.incomplete_reasons.push(format!(
            "{loc}: /Metadata stream is not valid UTF-8 or UTF-16"
        )),
    }
}

fn decode_xmp_text(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        if rest.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        return String::from_utf16(&units).ok();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        if rest.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        return String::from_utf16(&units).ok();
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(body).ok().map(str::to_owned)
}

#[expect(
    clippy::too_many_arguments,
    reason = "recursive resource walk tracks document, page number, cycle/depth guards, and audit surface"
)]
fn audit_resources_recursive(
    doc: &mut Document<'_>,
    resources: &Dict,
    page_num: usize,
    loc_prefix: &str,
    depth: usize,
    nodes_seen: &mut usize,
    visited_xobjects: &mut HashSet<u32>,
    visited_properties: &mut HashSet<u32>,
    surface: &mut PdfAuditSurface,
) {
    *nodes_seen += 1;
    if *nodes_seen > MAX_RESOURCE_NODES {
        surface.incomplete_reasons.push(format!(
            "{loc_prefix}: resource audit exceeded {MAX_RESOURCE_NODES}-node limit"
        ));
        return;
    }
    if depth > MAX_XOBJECT_DEPTH {
        surface.incomplete_reasons.push(format!(
            "{loc_prefix}: Form XObject recursion exceeded {MAX_XOBJECT_DEPTH}-level limit"
        ));
        return;
    }

    // 1. Inspect `/Properties` for `/ActualText`, `/Alt`, and `/E` marked-content dictionaries.
    match doc.lookup(resources, "Properties") {
        Ok(Object::Dict(props)) => {
            for (prop_name, prop_val) in props.iter() {
                if let Some(id) = prop_val.ref_id()
                    && !visited_properties.insert(id)
                {
                    continue;
                }
                match doc.resolve(prop_val) {
                    Ok(Object::Dict(prop_dict)) => {
                        let prop_loc = format!("{loc_prefix}:prop-{prop_name}");
                        collect_marked_dict_strings(doc, &prop_dict, &prop_loc, surface);
                    }
                    Ok(_) => {}
                    Err(err) => surface.incomplete_reasons.push(format!(
                        "{loc_prefix}:prop-{prop_name}: could not resolve property dict: {err}"
                    )),
                }
            }
        }
        Ok(_) => {}
        Err(err) => surface.incomplete_reasons.push(format!(
            "{loc_prefix}: could not resolve /Properties: {err}"
        )),
    }

    // 2. Inspect `/XObject` for embedded JPEGs, image XMP metadata, and nested Form XObjects.
    match doc.lookup(resources, "XObject") {
        Ok(Object::Dict(xobj_dict)) => {
            for (name, val) in xobj_dict.iter() {
                if let Some(id) = val.ref_id()
                    && !visited_xobjects.insert(id)
                {
                    continue;
                }
                let xobj_loc = format!("{loc_prefix}:xobj-{name}");
                let resolved = match doc.resolve(val) {
                    Ok(obj) => obj,
                    Err(err) => {
                        surface
                            .incomplete_reasons
                            .push(format!("{xobj_loc}: could not resolve XObject: {err}"));
                        continue;
                    }
                };
                let Object::Stream(stream) = resolved else {
                    continue;
                };
                let subtype = doc
                    .lookup(&stream.dict, "Subtype")
                    .ok()
                    .and_then(|o| o.as_name().map(str::to_owned));
                match subtype.as_deref() {
                    Some("Image") => {
                        let is_dct = match doc.lookup(&stream.dict, "Filter") {
                            Ok(Object::Name(f)) => f.as_ref() == "DCTDecode",
                            Ok(Object::Array(arr)) => {
                                arr.iter().any(|f| f.as_name() == Some("DCTDecode"))
                            }
                            _ => false,
                        };
                        if is_dct {
                            surface.embedded_jpegs.push((
                                format!("{loc_prefix}:image-{name}"),
                                doc.raw_stream_bytes(&stream).to_vec(),
                            ));
                        }
                        extract_stream_xmp(doc, &stream.dict, &format!("{xobj_loc}:xmp"), surface);
                    }
                    Some("Form") => {
                        extract_stream_xmp(doc, &stream.dict, &format!("{xobj_loc}:xmp"), surface);
                        match doc.decode_stream(&stream) {
                            Ok(Ok(form_bytes)) => {
                                let form_text =
                                    scan_audit_content_stream(doc, &form_bytes, &xobj_loc, surface);
                                if !form_text.trim().is_empty() {
                                    surface.raw_stream_texts.push((page_num, form_text));
                                }
                            }
                            Ok(Err(msg)) => {
                                surface.incomplete_reasons.push(format!(
                                    "{xobj_loc}: Form XObject stream decode failed: {msg}"
                                ));
                            }
                            Err(err) => {
                                surface.incomplete_reasons.push(format!(
                                    "{xobj_loc}: Form XObject stream budget error: {err}"
                                ));
                            }
                        }
                        match doc.lookup(&stream.dict, "Resources") {
                            Ok(Object::Dict(sub_res)) => {
                                audit_resources_recursive(
                                    doc,
                                    &sub_res,
                                    page_num,
                                    &xobj_loc,
                                    depth + 1,
                                    nodes_seen,
                                    visited_xobjects,
                                    visited_properties,
                                    surface,
                                );
                            }
                            Ok(_) => {}
                            Err(err) => surface.incomplete_reasons.push(format!(
                                "{xobj_loc}: could not resolve Form /Resources: {err}"
                            )),
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(_) => {}
        Err(err) => surface
            .incomplete_reasons
            .push(format!("{loc_prefix}: could not resolve /XObject: {err}")),
    }
}

/// Extracts all inspectable text, metadata, structure-tree, annotation, and
/// embedded JPEG surfaces from a PDF byte buffer for redaction verification.
pub fn extract_pdf_audit_surface(bytes: &[u8]) -> Result<PdfAuditSurface> {
    let context = Context::pure();
    let mut doc = Document::open(bytes, &context)?;
    let catalog = doc.catalog()?;
    let pages = doc.pages()?;
    let mut surface = PdfAuditSurface {
        page_count: pages.len(),
        ..PdfAuditSurface::default()
    };

    // Inspect Catalog `/Metadata` XMP stream and fail closed if present but undecodable.
    match doc.lookup(&catalog, "Metadata") {
        Ok(Object::Null) => {}
        Ok(Object::Stream(stream)) => match doc.decode_stream(&stream) {
            Ok(Ok(decoded)) => match String::from_utf8(decoded) {
                Ok(xml) => surface.xmp_metadata = Some(xml),
                Err(_) => surface
                    .incomplete_reasons
                    .push("pdf:xmp: catalog /Metadata stream is not valid UTF-8".to_owned()),
            },
            Ok(Err(msg)) => surface
                .incomplete_reasons
                .push(format!("pdf:xmp: catalog /Metadata decode failed: {msg}")),
            Err(err) => surface
                .incomplete_reasons
                .push(format!("pdf:xmp: catalog /Metadata budget error: {err}")),
        },
        Ok(_) => {}
        Err(err) => surface.incomplete_reasons.push(format!(
            "pdf:xmp: could not resolve catalog /Metadata: {err}"
        )),
    }

    if let Some(info) = doc.info()? {
        for (key, val) in info.iter() {
            if let Ok(Object::Str(raw)) = doc.resolve(val) {
                let text = text_string(&raw);
                if !text.is_empty() {
                    surface.info_entries.push((key.clone(), text));
                }
            }
        }
    }

    let mut cache = ResourceCache::default();
    let mut budget = Budget::new(&context);
    let mut visited_xobjects: HashSet<u32> = HashSet::new();
    let mut visited_properties: HashSet<u32> = HashSet::new();
    let mut resource_nodes = 0usize;

    for (idx, page) in pages.iter().enumerate() {
        let page_num = idx + 1;
        let page_prefix = format!("pdf:page-{page_num}");
        let interpreted = content::interpret(&mut doc, &mut cache, &mut budget, page)?;
        if interpreted.skipped_streams > 0 {
            surface.incomplete_reasons.push(format!(
                "{page_prefix}: content interpreter skipped {} undecodable stream(s)",
                interpreted.skipped_streams
            ));
        }
        if interpreted.truncated {
            surface.incomplete_reasons.push(format!(
                "{page_prefix}: content interpreter was truncated by page work limit"
            ));
        }
        if budget.exhausted {
            surface.incomplete_reasons.push(format!(
                "{page_prefix}: document content audit budget was exhausted"
            ));
        }
        let page_text = join_interpreted_runs(&interpreted.runs);
        surface.page_texts.push((page_num, page_text));

        match page_content_bytes(&mut doc, page) {
            Ok(raw_stream) => {
                let decoded_operands =
                    scan_audit_content_stream(&mut doc, &raw_stream, &page_prefix, &mut surface);
                if !decoded_operands.trim().is_empty() {
                    surface.raw_stream_texts.push((page_num, decoded_operands));
                }
            }
            Err(reason) => {
                surface
                    .incomplete_reasons
                    .push(format!("{page_prefix}: {reason}"));
            }
        }

        if let Ok(annots_obj) = doc.lookup(&page.dict, "Annots")
            && let Some(annots) = annots_obj.as_array()
        {
            for (aidx, annot) in annots.iter().enumerate() {
                let Ok(resolved) = doc.resolve(annot) else {
                    surface.incomplete_reasons.push(format!(
                        "{page_prefix}:annot-{}: could not resolve annotation",
                        aidx + 1
                    ));
                    continue;
                };
                let Some(dict) = resolved.as_dict() else {
                    continue;
                };
                if let Ok(Object::Str(raw)) = doc.lookup(dict, "Contents") {
                    let text = text_string(&raw);
                    if !text.is_empty() {
                        surface
                            .link_uris
                            .push((format!("{page_prefix}:annot-{}:Contents", aidx + 1), text));
                    }
                }
                if let Ok(act_obj) = doc.lookup(dict, "A")
                    && let Some(act) = act_obj.as_dict()
                    && let Ok(Object::Str(raw)) = doc.lookup(act, "URI")
                {
                    let uri = text_string(&raw);
                    if !uri.is_empty() {
                        surface
                            .link_uris
                            .push((format!("{page_prefix}:annot-{}:URI", aidx + 1), uri));
                    }
                }
            }
        }

        audit_resources_recursive(
            &mut doc,
            &page.resources,
            page_num,
            &page_prefix,
            0,
            &mut resource_nodes,
            &mut visited_xobjects,
            &mut visited_properties,
            &mut surface,
        );
    }

    // Walk structure tree for /ActualText, /Alt, and /E.
    if let Ok(root_obj) = doc.lookup(&catalog, "StructTreeRoot")
        && let Some(root) = root_obj.as_dict()
    {
        let mut visited: HashSet<u32> = HashSet::new();
        let mut nodes = 0usize;
        let mut stack: Vec<Object> = root.get("K").cloned().into_iter().collect();
        while let Some(item) = stack.pop() {
            nodes += 1;
            if nodes > MAX_STRUCT_NODES {
                surface.incomplete_reasons.push(format!(
                    "pdf:struct: structure tree traversal exceeded {MAX_STRUCT_NODES}-node limit"
                ));
                break;
            }
            if let Some(id) = item.ref_id()
                && !visited.insert(id)
            {
                continue;
            }
            let resolved = match doc.resolve(&item) {
                Ok(obj) => obj,
                Err(err) => {
                    surface.incomplete_reasons.push(format!(
                        "pdf:struct: could not resolve structure tree node: {err}"
                    ));
                    continue;
                }
            };
            match resolved {
                Object::Array(kids) => {
                    for kid in kids.iter().rev() {
                        stack.push(kid.clone());
                    }
                }
                Object::Dict(dict) => {
                    let tag = dict
                        .get("S")
                        .and_then(Object::as_name)
                        .unwrap_or("StructElem");
                    collect_marked_dict_strings(
                        &mut doc,
                        &dict,
                        &format!("pdf:struct:{tag}"),
                        &mut surface,
                    );
                    if let Some(k) = dict.get("K") {
                        stack.push(k.clone());
                    }
                }
                _ => {}
            }
        }
    }

    Ok(surface)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use weavon_ast::{Attr, Block, Inline, Meta, MetaValue, Pandoc, Target};
    use weavon_core::Context;

    use crate::{EmbeddedPdfOptions, PdfStandard, write_embedded_pdf};

    fn sample_doc() -> Pandoc {
        let mut meta = Meta::default();
        meta.0.insert(
            "title".into(),
            MetaValue::MetaString("Compliance Test Document".into()),
        );
        meta.0
            .insert("lang".into(), MetaValue::MetaString("en-US".into()));
        Pandoc {
            meta,
            blocks: vec![
                Block::header(1, Attr::default(), vec![Inline::Str("Introduction".into())]),
                Block::Para(vec![
                    Inline::Str("Visit ".into()),
                    Inline::link(
                        Attr::default(),
                        vec![Inline::Str("Weavon".into())],
                        Target::new("https://weavon.org", ""),
                    ),
                    Inline::Str(" for details.".into()),
                ]),
            ],
        }
    }

    fn build_minimal_pdf(objects: &[&str], trailer_extra: &str, binary_comment: bool) -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        if binary_comment {
            pdf.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");
        }
        let mut offsets = Vec::new();
        for (idx, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", idx + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for off in offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R{trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn weavon_default_pdf_passes_both_pdfa_2u_and_pdfua_1() {
        let doc = sample_doc();
        let mut ctx = Context::pure();
        let pdf = write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();

        let report = check_pdf_compliance(&pdf, ComplianceStandard::All);
        assert!(
            report.passed,
            "Expected Weavon default PDF to pass All:\n{}",
            report.format_human()
        );
        assert!(report.format_json().contains("\"passed\": true"));
    }

    #[test]
    fn weavon_pdfa_only_and_pdfua_only_pass_their_standards() {
        let doc = sample_doc();

        let mut ctx_a = Context::pure();
        let opts_a = EmbeddedPdfOptions {
            standards: Some(vec![PdfStandard::A2u]),
            ..EmbeddedPdfOptions::default()
        };
        let pdf_a = write_embedded_pdf(&doc, &opts_a, &mut ctx_a).unwrap();
        let rep_a = check_pdf_compliance(&pdf_a, ComplianceStandard::PdfA2u);
        assert!(rep_a.passed, "{}", rep_a.format_human());
        let rep_a_ua = check_pdf_compliance(&pdf_a, ComplianceStandard::PdfUa1);
        assert!(
            !rep_a_ua.passed,
            "PDF/A-only PDF should fail pdfua.xmp_metadata"
        );
        assert!(
            rep_a_ua
                .checks
                .iter()
                .any(|c| c.id == "pdfua.xmp_metadata" && !c.passed)
        );

        let mut ctx_u = Context::pure();
        let opts_u = EmbeddedPdfOptions {
            standards: Some(vec![PdfStandard::Ua1]),
            ..EmbeddedPdfOptions::default()
        };
        let pdf_u = write_embedded_pdf(&doc, &opts_u, &mut ctx_u).unwrap();
        let rep_u = check_pdf_compliance(&pdf_u, ComplianceStandard::PdfUa1);
        assert!(rep_u.passed, "{}", rep_u.format_human());
        let rep_u_a = check_pdf_compliance(&pdf_u, ComplianceStandard::PdfA2u);
        assert!(
            !rep_u_a.passed,
            "PDF/UA-only PDF should fail PDF/A-2u OutputIntents and XMP"
        );
        assert!(
            rep_u_a
                .checks
                .iter()
                .any(|c| c.id == "pdfa.output_intents" && !c.passed)
        );
    }

    #[test]
    fn synthetic_non_compliant_pdfs_fail_specific_checks() {
        // 1. Missing /Lang, missing /OutputIntents, unembedded Helvetica font, missing /ToUnicode,
        //    missing /MarkInfo, missing /ViewerPreferences, unbalanced BDC, Figure without /Alt,
        //    Link without /Contents & /StructParent, JavaScript OpenAction!
        let content = "/P <</MCID 0>> BDC BT /F1 12 Tf (Hello) Tj ET"; // unclosed BDC!
        let content_obj = format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        );
        let pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /OpenAction << /S /JavaScript /JS (app.alert(1)) >> /StructTreeRoot 7 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R /Annots [6 0 R] >>",
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
                &content_obj,
                "<< /Type /Annot /Subtype /Link /Rect [0 0 50 20] /A << /S /URI /URI (https://example.com) >> >>",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [8 0 R] >>",
                "<< /Type /StructElem /S /Figure /P 7 0 R >>",
            ],
            "",
            false,
        );

        let report = check_pdf_compliance(&pdf, ComplianceStandard::All);
        assert!(!report.passed);
        let failed: HashSet<&str> = report
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| c.id.as_str())
            .collect();
        for expected_fail in [
            "pdfa.header",
            "pdfa.trailer_id",
            "pdfa.xmp_metadata",
            "pdfa.output_intents",
            "pdfa.fonts_embedded",
            "pdfa.fonts_to_unicode",
            "pdfa.no_forbidden_actions",
            "pdfua.xmp_metadata",
            "pdfua.mark_info",
            "pdfua.viewer_preferences",
            "pdfua.lang",
            "pdfua.xmp_title",
            "pdfua.figure_alt",
            "pdfua.link_annotations",
            "pdfua.balanced_marked_content",
        ] {
            assert!(
                failed.contains(expected_fail),
                "Expected check {expected_fail} to fail. Failed set: {failed:?}\n{}",
                report.format_human()
            );
        }

        // 2. Encrypted PDF fails pdfa.no_encryption cleanly.
        let encrypted = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [] /Count 0 >>",
            ],
            " /Encrypt << /Filter /Standard /V 2 /R 3 >> /ID [<01> <01>]",
            true,
        );
        let enc_report = check_pdf_compliance(&encrypted, ComplianceStandard::PdfA2u);
        assert!(!enc_report.passed);
        assert!(
            enc_report
                .checks
                .iter()
                .any(|c| c.id == "pdfa.no_encryption" && !c.passed)
        );
    }

    #[test]
    fn stamped_pdf_stays_pdfa_2u_and_pdfua_1_compliant() {
        let doc = sample_doc();
        let mut ctx = Context::pure();
        let opts = EmbeddedPdfOptions {
            watermark: Some("CONFIDENTIAL".into()),
            bates: Some("CASE-000001".into()),
            ..EmbeddedPdfOptions::default()
        };
        let pdf = write_embedded_pdf(&doc, &opts, &mut ctx).unwrap();
        let report = check_pdf_compliance(&pdf, ComplianceStandard::All);
        assert!(
            report.passed,
            "Stamped PDF with watermark + Bates must pass PDF/A-2u and PDF/UA-1:\n{}",
            report.format_human()
        );
    }

    #[test]
    fn pdfa_accepts_1_4_and_standard_encoding_and_rejects_bad_icc_cmyk_actions_and_bogus_tounicode()
    {
        // 1. %PDF-1.4 with binary comment passes pdfa.header, simple font with WinAnsiEncoding passes pdfa.fonts_to_unicode,
        //    non-ICC OutputIntent fails pdfa.output_intents, /ResetForm fails pdfa.no_forbidden_actions.
        let mut pdf = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let bogus_icc = "not an icc profile";
        let bogus_icc_obj = format!(
            "<< /Length {} /N 3 >>\nstream\n{bogus_icc}\nendstream",
            bogus_icc.len()
        );
        let bogus_tu = "this is not a cmap";
        let bogus_tu_obj = format!(
            "<< /Length {} >>\nstream\n{bogus_tu}\nendstream",
            bogus_tu.len()
        );
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1 /DestOutputProfile 5 0 R >>] /OpenAction << /S /ResetForm >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 6 0 R >> >> >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /SimpleWinAnsi /Encoding /WinAnsiEncoding >>",
            &bogus_icc_obj,
            "<< /Type /Font /Subtype /Type0 /BaseFont /BogusCMap /ToUnicode 7 0 R >>",
            &bogus_tu_obj,
        ];
        let mut offsets = Vec::new();
        for (idx, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", idx + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for off in offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R /ID [<01> <01>] >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );

        let report = check_pdf_compliance(&pdf, ComplianceStandard::PdfA2u);
        let by_id: HashMap<&str, &ComplianceCheck> =
            report.checks.iter().map(|c| (c.id.as_str(), c)).collect();
        assert!(
            by_id["pdfa.header"].passed,
            "PDF 1.4 with binary comment must pass pdfa.header: {}",
            by_id["pdfa.header"].message
        );
        assert!(
            !by_id["pdfa.output_intents"].passed,
            "bogus ICC bytes must fail pdfa.output_intents"
        );
        assert!(
            !by_id["pdfa.no_forbidden_actions"].passed,
            "/ResetForm must fail pdfa.no_forbidden_actions"
        );
        assert!(
            !by_id["pdfa.fonts_to_unicode"].passed
                && by_id["pdfa.fonts_to_unicode"].message.contains("BogusCMap")
                && !by_id["pdfa.fonts_to_unicode"]
                    .message
                    .contains("SimpleWinAnsi"),
            "SimpleWinAnsi should be permitted while BogusCMap fails: {}",
            by_id["pdfa.fonts_to_unicode"].message
        );

        // 2. Valid sRGB ICC profile + DeviceCMYK operator fails pdfa.output_intents.
        let icc = weavon_data::fonts::srgb_v2_icc();
        let mut cmyk_pdf = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offs = Vec::new();
        let cmyk_stream = b"0 0 0 1 k 10 10 20 20 re f";
        let add_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &[u8]| {
            offs.push(buf.len());
            buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            buf.extend_from_slice(body);
            buf.extend_from_slice(b"\nendobj\n");
        };
        add_obj(
            &mut cmyk_pdf,
            &mut offs,
            1,
            b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1 /DestOutputProfile 5 0 R >>] >>",
        );
        add_obj(
            &mut cmyk_pdf,
            &mut offs,
            2,
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        );
        add_obj(
            &mut cmyk_pdf,
            &mut offs,
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>",
        );
        let mut s4 = format!("<< /Length {} >>\nstream\n", cmyk_stream.len()).into_bytes();
        s4.extend_from_slice(cmyk_stream);
        s4.extend_from_slice(b"\nendstream");
        add_obj(&mut cmyk_pdf, &mut offs, 4, &s4);
        let mut s5 = format!("<< /Length {} /N 3 >>\nstream\n", icc.len()).into_bytes();
        s5.extend_from_slice(icc);
        s5.extend_from_slice(b"\nendstream");
        add_obj(&mut cmyk_pdf, &mut offs, 5, &s5);
        let xref = cmyk_pdf.len();
        cmyk_pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for off in offs {
            cmyk_pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        cmyk_pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size 6 /Root 1 0 R /ID [<01> <01>] >>\nstartxref\n{xref}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let cmyk_rep = check_pdf_compliance(&cmyk_pdf, ComplianceStandard::PdfA2u);
        assert!(
            cmyk_rep.checks.iter().any(|c| c.id == "pdfa.output_intents"
                && !c.passed
                && c.message.contains("DeviceCMYK")),
            "DeviceCMYK with sRGB OutputIntent must fail: {}",
            cmyk_rep.format_human()
        );
    }

    #[test]
    fn pdfua_requires_tabs_s_and_tagged_painting_operators() {
        // Balanced BDC/EMC, PLUS untagged `BT (leak) Tj ET`, PLUS `/Annots` without `/Tabs /S`.
        let content = "/P <</MCID 0>> BDC EMC BT /F1 12 Tf (Untagged) Tj ET";
        let content_obj = format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        );
        let pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Annots [5 0 R] >>",
                &content_obj,
                "<< /Type /Annot /Subtype /Link /Rect [0 0 50 20] /Contents (Link) /StructParent 1 >>",
            ],
            "",
            true,
        );
        let report = check_pdf_compliance(&pdf, ComplianceStandard::PdfUa1);
        assert!(
            report
                .checks
                .iter()
                .any(|c| c.id == "pdfua.page_tabs" && !c.passed),
            "annotated page without /Tabs /S must fail pdfua.page_tabs: {}",
            report.format_human()
        );
        assert!(
            report
                .checks
                .iter()
                .any(|c| c.id == "pdfua.balanced_marked_content"
                    && !c.passed
                    && c.message.contains("untagged")),
            "untagged Tj outside BDC/EMC must fail pdfua.balanced_marked_content: {}",
            report.format_human()
        );
    }

    #[test]
    fn audit_surface_walks_properties_form_xobjects_nested_jpegs_joins_split_runs_and_ignores_operators()
     {
        let page_stream = "/Span /MC0 BDC BT /F1 12 Tf [(Split) -5 (Secret77)] TJ ET EMC /Fm1 Do";
        let page_obj = format!(
            "<< /Length {} >>\nstream\n{page_stream}\nendstream",
            page_stream.len()
        );
        let form_stream = "BT /F1 12 Tf (FormSecret88) Tj ET /Im1 Do";
        let form_obj = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /Im1 7 0 R >> >> /Length {} >>\nstream\n{form_stream}\nendstream",
            form_stream.len()
        );
        let jpeg_stub = "\u{00FF}\u{00D8}\u{00FF}\u{00D9}";
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        let add = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &[u8]| {
            offs.push(buf.len());
            buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            buf.extend_from_slice(body);
            buf.extend_from_slice(b"\nendobj\n");
        };
        add(&mut pdf, &mut offs, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
        add(
            &mut pdf,
            &mut offs,
            2,
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        );
        add(
            &mut pdf,
            &mut offs,
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Properties << /MC0 5 0 R >> /XObject << /Fm1 6 0 R >> >> /Contents 4 0 R >>",
        );
        add(&mut pdf, &mut offs, 4, page_obj.as_bytes());
        add(&mut pdf, &mut offs, 5, b"<< /ActualText (PropSecret99) >>");
        add(&mut pdf, &mut offs, 6, form_obj.as_bytes());
        let mut img = b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /DCTDecode /Length 4 >>\nstream\n".to_vec();
        img.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xD9]);
        img.extend_from_slice(b"\nendstream");
        let _ = jpeg_stub;
        add(&mut pdf, &mut offs, 7, &img);
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
        for off in offs {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );

        let surface = extract_pdf_audit_surface(&pdf).unwrap();
        assert!(
            surface.incomplete_reasons.is_empty(),
            "{:?}",
            surface.incomplete_reasons
        );
        assert!(
            surface
                .actual_texts
                .iter()
                .any(|(_, v)| v == "PropSecret99"),
            "expected /Properties /ActualText: {:?}",
            surface.actual_texts
        );
        assert!(
            surface
                .raw_stream_texts
                .iter()
                .any(|(_, s)| s.contains("SplitSecret77")),
            "expected joined TJ token SplitSecret77: {:?}",
            surface.raw_stream_texts
        );
        assert!(
            surface
                .raw_stream_texts
                .iter()
                .any(|(_, s)| s.contains("FormSecret88")),
            "expected Form XObject text FormSecret88: {:?}",
            surface.raw_stream_texts
        );
        assert!(
            surface
                .raw_stream_texts
                .iter()
                .all(|(_, s)| !s.contains("BT") && !s.contains("Tf")),
            "raw PDF operator names must not pollute raw_stream_texts: {:?}",
            surface.raw_stream_texts
        );
        assert_eq!(
            surface.embedded_jpegs.len(),
            1,
            "nested JPEG inside Form XObject must be discovered"
        );

        // Undecodable content stream must populate incomplete_reasons (fail closed).
        let bad_stream = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>",
                "<< /Filter /FlateDecode /Length 4 >>\nstream\nXXXX\nendstream",
            ],
            "",
            true,
        );
        let bad_surface = extract_pdf_audit_surface(&bad_stream).unwrap();
        assert!(
            !bad_surface.incomplete_reasons.is_empty(),
            "undecodable content stream must record incomplete_reasons"
        );
    }

    #[test]
    fn pdfua_rejects_skipped_headings_and_untagged_or_altless_images_and_supports_a2b_and_a2u_title()
     {
        // 1. Standard parser accepts both short and long forms.
        for (raw, expected) in [
            ("a-2u", ComplianceStandard::PdfA2u),
            ("pdfa-2u", ComplianceStandard::PdfA2u),
            ("a-2b", ComplianceStandard::PdfA2b),
            ("pdfa-2b", ComplianceStandard::PdfA2b),
            ("ua-1", ComplianceStandard::PdfUa1),
            ("pdfua-1", ComplianceStandard::PdfUa1),
        ] {
            assert_eq!(ComplianceStandard::parse(raw), Some(expected), "{raw}");
        }

        // 2. Skipped heading levels (H1 -> H3 and H1 -> H4) fail pdfua.heading_hierarchy.
        let skipped_doc = Pandoc {
            meta: sample_doc().meta,
            blocks: vec![
                Block::header(1, Attr::default(), vec![Inline::Str("Top".into())]),
                Block::header(3, Attr::default(), vec![Inline::Str("Skipped H3".into())]),
                Block::header(1, Attr::default(), vec![Inline::Str("Again".into())]),
                Block::header(4, Attr::default(), vec![Inline::Str("Skipped H4".into())]),
            ],
        };
        let mut ctx = Context::pure();
        let skipped_pdf =
            write_embedded_pdf(&skipped_doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
        let ua_rep = check_pdf_compliance(&skipped_pdf, ComplianceStandard::PdfUa1);
        assert!(!ua_rep.passed, "{}", ua_rep.format_human());
        assert!(
            ua_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.heading_hierarchy"
                    && !c.passed
                    && c.message.contains("H1 -> H3")),
            "{}",
            ua_rep.format_human()
        );
        let all_rep = check_pdf_compliance(&skipped_pdf, ComplianceStandard::All);
        assert!(!all_rep.passed);

        // 3. Visible content image without /Alt fails pdfua.figure_alt (cannot bypass as /Artifact).
        let tiny_jpeg = include_bytes!("../tests/fixtures/rgb.jpg");
        let img_doc = Pandoc {
            meta: sample_doc().meta,
            blocks: vec![Block::Para(vec![Inline::image(
                Attr::default(),
                Vec::new(),
                Target::new("pic.jpg", ""),
            )])],
        };
        let mut img_ctx = Context::pure();
        img_ctx.media.insert(
            "pic.jpg",
            weavon_core::MediaItem {
                mime_type: "image/jpeg".into(),
                contents: tiny_jpeg.to_vec(),
            },
        );
        let img_pdf =
            write_embedded_pdf(&img_doc, &EmbeddedPdfOptions::default(), &mut img_ctx).unwrap();
        let fig_rep = check_pdf_compliance(&img_pdf, ComplianceStandard::PdfUa1);
        assert!(!fig_rep.passed, "{}", fig_rep.format_human());
        assert!(
            fig_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && !c.passed),
            "image without alt must fail pdfua.figure_alt:\n{}",
            fig_rep.format_human()
        );

        // 4. Synthetic PDF drawing /Subtype /Image inside /P (outside /Figure) also fails pdfua.figure_alt.
        let untagged_img_stream = "/P <</MCID 0>> BDC q 50 0 0 50 10 10 cm /Im1 Do Q EMC";
        let untagged_img_obj = format!(
            "<< /Length {} >>\nstream\n{untagged_img_stream}\nendstream",
            untagged_img_stream.len()
        );
        let synth_untagged = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>",
                &untagged_img_obj,
                "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [7 0 R] >>",
                "<< /Type /StructElem /S /P /P 6 0 R /Pg 3 0 R /K [0] >>",
            ],
            "",
            true,
        );
        let synth_rep = check_pdf_compliance(&synth_untagged, ComplianceStandard::PdfUa1);
        assert!(
            synth_rep.checks.iter().any(|c| c.id == "pdfua.figure_alt"
                && !c.passed
                && c.message.contains("lack a /Figure")),
            "{}",
            synth_rep.format_human()
        );

        // 5. --pdf-standard=a-2u preserves <dc:title> even without explicit YAML title.
        let no_meta_doc = Pandoc {
            meta: Meta::default(),
            blocks: vec![Block::header(
                1,
                Attr::default(),
                vec![Inline::Str("Heading Title".into())],
            )],
        };
        let mut a2u_ctx = Context::pure();
        let a2u_pdf = write_embedded_pdf(
            &no_meta_doc,
            &EmbeddedPdfOptions {
                standards: Some(vec![PdfStandard::A2u]),
                ..EmbeddedPdfOptions::default()
            },
            &mut a2u_ctx,
        )
        .unwrap();
        let a2u_ua = check_pdf_compliance(&a2u_pdf, ComplianceStandard::PdfUa1);
        assert!(
            a2u_ua
                .checks
                .iter()
                .any(|c| c.id == "pdfua.xmp_title" && c.passed),
            "a-2u must preserve dc:title:\n{}",
            a2u_ua.format_human()
        );

        // 6. --pdf-standard=a-2b passes PdfA2b and fails PdfA2u.
        let mut a2b_ctx = Context::pure();
        let a2b_pdf = write_embedded_pdf(
            &sample_doc(),
            &EmbeddedPdfOptions {
                standards: Some(vec![PdfStandard::A2b]),
                ..EmbeddedPdfOptions::default()
            },
            &mut a2b_ctx,
        )
        .unwrap();
        let rep_2b = check_pdf_compliance(&a2b_pdf, ComplianceStandard::PdfA2b);
        assert!(rep_2b.passed, "{}", rep_2b.format_human());
        let rep_2u = check_pdf_compliance(&a2b_pdf, ComplianceStandard::PdfA2u);
        assert!(!rep_2u.passed, "a-2b PDF must fail PdfA2u check");
    }

    #[test]
    fn pdfua1_hardening_rejects_unembedded_fonts_h2_first_form_reuse_unreferenced_figure_and_commented_xmp()
     {
        // 1. PDF/UA-1 must check embedded fonts and /ToUnicode even without PdfA2u.
        let unembedded_font_pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /ViewerPreferences << /DisplayDocTitle true >> /Lang (en) /Metadata 5 0 R /StructTreeRoot 6 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Tabs /S /Resources << /Font << /F1 7 0 R >> >> /Contents 4 0 R >>",
                "<< /Length 34 >>\nstream\n/P <</MCID 0>> BDC BT /F1 11 Tf (Hi) Tj ET EMC\nendstream",
                "<< /Type /Metadata /Subtype /XML /Length 137 >>\nstream\n<x:xmpmeta><rdf:RDF><rdf:Description><pdfuaid:part>1</pdfuaid:part><dc:title><rdf:Alt><rdf:li>T</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta>\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [8 0 R] >>",
                "<< /Type /Font /Subtype /Type1 /BaseFont /CustomUnembedded >>",
                "<< /Type /StructElem /S /P /P 6 0 R /Pg 3 0 R /K [0] >>",
            ],
            "",
            true,
        );
        let ua_font_rep = check_pdf_compliance(&unembedded_font_pdf, ComplianceStandard::PdfUa1);
        assert!(!ua_font_rep.passed, "{}", ua_font_rep.format_human());
        assert!(
            ua_font_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.fonts_embedded" && !c.passed),
            "unembedded font must fail pdfua.fonts_embedded:\n{}",
            ua_font_rep.format_human()
        );
        assert!(
            ua_font_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.fonts_to_unicode" && !c.passed),
            "missing /ToUnicode must fail pdfua.fonts_to_unicode:\n{}",
            ua_font_rep.format_human()
        );

        // Paired positive: default Weavon PDF passes both pdfua.fonts_embedded & pdfua.fonts_to_unicode.
        let mut ok_ctx = Context::pure();
        let ok_pdf =
            write_embedded_pdf(&sample_doc(), &EmbeddedPdfOptions::default(), &mut ok_ctx).unwrap();
        let ok_ua = check_pdf_compliance(&ok_pdf, ComplianceStandard::PdfUa1);
        assert!(
            ok_ua
                .checks
                .iter()
                .any(|c| c.id == "pdfua.fonts_embedded" && c.passed)
                && ok_ua
                    .checks
                    .iter()
                    .any(|c| c.id == "pdfua.fonts_to_unicode" && c.passed),
            "{}",
            ok_ua.format_human()
        );

        // 2. First heading H2 (or deeper, Matterhorn 14-002) must fail pdfua.heading_hierarchy.
        let h2_first_doc = Pandoc {
            meta: sample_doc().meta,
            blocks: vec![
                Block::header(2, Attr::default(), vec![Inline::Str("Starts at H2".into())]),
                Block::Para(vec![Inline::Str("Body.".into())]),
            ],
        };
        let mut h2_ctx = Context::pure();
        let h2_pdf =
            write_embedded_pdf(&h2_first_doc, &EmbeddedPdfOptions::default(), &mut h2_ctx).unwrap();
        let h2_rep = check_pdf_compliance(&h2_pdf, ComplianceStandard::PdfUa1);
        assert!(
            h2_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.heading_hierarchy" && !c.passed),
            "first heading H2 must fail pdfua.heading_hierarchy:\n{}",
            h2_rep.format_human()
        );

        // Paired positive: H1 -> H2 passes.
        let h1_h2_doc = Pandoc {
            meta: sample_doc().meta,
            blocks: vec![
                Block::header(1, Attr::default(), vec![Inline::Str("Starts at H1".into())]),
                Block::header(2, Attr::default(), vec![Inline::Str("Subheading".into())]),
            ],
        };
        let mut h1_ctx = Context::pure();
        let h1_pdf =
            write_embedded_pdf(&h1_h2_doc, &EmbeddedPdfOptions::default(), &mut h1_ctx).unwrap();
        let h1_rep = check_pdf_compliance(&h1_pdf, ComplianceStandard::PdfUa1);
        assert!(
            h1_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.heading_hierarchy" && c.passed),
            "{}",
            h1_rep.format_human()
        );

        // 3. Form XObject reuse: tagged/artifact first, untagged second must still fail pdfua.figure_alt!
        let form_reuse_stream = "/Artifact BMC /Fm1 Do EMC /Fm1 Do";
        let form_reuse_obj = format!(
            "<< /Length {} >>\nstream\n{form_reuse_stream}\nendstream",
            form_reuse_stream.len()
        );
        let form_reuse_pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Fm1 5 0 R >> >> /Contents 4 0 R >>",
                &form_reuse_obj,
                "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /XObject << /Im1 6 0 R >> >> /Length 7 >>\nstream\n/Im1 Do\nendstream",
                "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [] >>",
            ],
            "",
            true,
        );
        let reuse_rep = check_pdf_compliance(&form_reuse_pdf, ComplianceStandard::PdfUa1);
        assert!(
            reuse_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && !c.passed),
            "untagged reuse of Form XObject after artifact use must fail pdfua.figure_alt:\n{}",
            reuse_rep.format_human()
        );

        // Paired positive: both uses inside /Artifact pass pdfua.figure_alt.
        let both_art_stream = "/Artifact BMC /Fm1 Do EMC /Artifact BMC /Fm1 Do EMC";
        let both_art_obj = format!(
            "<< /Length {} >>\nstream\n{both_art_stream}\nendstream",
            both_art_stream.len()
        );
        let both_art_pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Fm1 5 0 R >> >> /Contents 4 0 R >>",
                &both_art_obj,
                "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /XObject << /Im1 6 0 R >> >> /Length 7 >>\nstream\n/Im1 Do\nendstream",
                "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [] >>",
            ],
            "",
            true,
        );
        let both_art_rep = check_pdf_compliance(&both_art_pdf, ComplianceStandard::PdfUa1);
        assert!(
            both_art_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && c.passed),
            "{}",
            both_art_rep.format_human()
        );

        // 4. Unreferenced /Figure BMC and /Figure <</MCID 99>> BDC must fail pdfua.figure_alt.
        for fake_stream in [
            "/Figure BMC /Im1 Do EMC",
            "/Figure << /MCID 99 >> BDC /Im1 Do EMC",
        ] {
            let obj = format!(
                "<< /Length {} >>\nstream\n{fake_stream}\nendstream",
                fake_stream.len()
            );
            let pdf = build_minimal_pdf(
                &[
                    "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R >>",
                    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>",
                    &obj,
                    "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                    "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [7 0 R] >>",
                    "<< /Type /StructElem /S /Figure /Alt (Real) /P 6 0 R /Pg 3 0 R /K [0] >>",
                ],
                "",
                true,
            );
            let rep = check_pdf_compliance(&pdf, ComplianceStandard::PdfUa1);
            assert!(
                rep.checks
                    .iter()
                    .any(|c| c.id == "pdfua.figure_alt" && !c.passed),
                "fake figure stream `{fake_stream}` must fail pdfua.figure_alt:\n{}",
                rep.format_human()
            );
        }

        // Paired positive: /Figure << /MCID 0 >> BDC referenced from /StructTreeRoot with /Alt passes.
        let good_fig_stream = "/Figure << /MCID 0 >> BDC /Im1 Do EMC";
        let good_fig_obj = format!(
            "<< /Length {} >>\nstream\n{good_fig_stream}\nendstream",
            good_fig_stream.len()
        );
        let good_fig_pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>",
                &good_fig_obj,
                "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [7 0 R] >>",
                "<< /Type /StructElem /S /Figure /Alt (Real) /P 6 0 R /Pg 3 0 R /K [0] >>",
            ],
            "",
            true,
        );
        let good_fig_rep = check_pdf_compliance(&good_fig_pdf, ComplianceStandard::PdfUa1);
        assert!(
            good_fig_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && c.passed),
            "{}",
            good_fig_rep.format_human()
        );

        // 5. XML comments in XMP must not spoof <dc:title> or <pdfuaid:part>.
        for bogus_xmp in [
            "<x:xmpmeta><!-- <dc:title>Fake</dc:title> --><pdfuaid:part>1</pdfuaid:part></x:xmpmeta>",
            "<x:xmpmeta><dc:title><!-- Fake --></dc:title><pdfuaid:part>1</pdfuaid:part></x:xmpmeta>",
            "<x:xmpmeta><dc:title/><pdfuaid:part>1</pdfuaid:part></x:xmpmeta>",
        ] {
            let (ok, msg) = check_xmp_title(Some(bogus_xmp));
            assert!(
                !ok,
                "commented/empty XMP title must fail: {bogus_xmp} -> {msg}"
            );
        }
        let (comment_ua_ok, _) = check_pdfua_xmp(Some(
            "<x:xmpmeta><!-- <pdfuaid:part>1</pdfuaid:part> --></x:xmpmeta>",
        ));
        assert!(!comment_ua_ok, "commented pdfuaid:part must fail");

        // Paired positive: XML comment before real <dc:title> still passes.
        let (real_ok, _) = check_xmp_title(Some(
            "<x:xmpmeta><!-- <dc:title>Fake</dc:title> --><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Real &amp; Valid</rdf:li></rdf:Alt></dc:title></x:xmpmeta>",
        ));
        assert!(real_ok, "real dc:title after XML comment must pass");
    }

    #[test]
    fn xmp_scanner_handles_utf8_bom_and_rejects_plain_text_false_positives() {
        // UTF-8 BOM prefix must not panic and must recognize real attributes and elements.
        let bom_pdfa = "\u{feff}<x:xmpmeta><rdf:RDF><rdf:Description pdfaid:part=\"2\" pdfaid:conformance=\"B\"/></rdf:RDF></x:xmpmeta>";
        let (pdfa_ok, pdfa_msg) = check_pdfa_xmp(Some(bom_pdfa), 'B');
        assert!(pdfa_ok, "BOM-prefixed PDF/A XMP must pass: {pdfa_msg}");

        let bom_pdfua = "\u{feff}<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta><rdf:RDF><rdf:Description pdfuaid:part='1'/></rdf:RDF></x:xmpmeta>";
        let (pdfua_ok, pdfua_msg) = check_pdfua_xmp(Some(bom_pdfua));
        assert!(pdfua_ok, "BOM-prefixed PDF/UA XMP must pass: {pdfua_msg}");

        // Non-ASCII text between tags must advance by UTF-8 char length without panicking.
        let non_ascii_xmp = "\u{feff}caf\u{00e9}<x:xmpmeta><rdf:RDF><rdf:Description pdfuaid:part=\"1\"/></rdf:RDF></x:xmpmeta>";
        let (non_ascii_ok, _) = check_pdfua_xmp(Some(non_ascii_xmp));
        assert!(non_ascii_ok);

        // Plain body text mentioning identification substrings outside XML attributes must fail.
        let text_only_pdfa = "<x:xmpmeta><rdf:RDF><rdf:Description><dc:description>Example pdfaid:part=\"2\" pdfaid:conformance=\"B\" text</dc:description></rdf:Description></rdf:RDF></x:xmpmeta>";
        let (text_pdfa_ok, _) = check_pdfa_xmp(Some(text_only_pdfa), 'B');
        assert!(
            !text_pdfa_ok,
            "plain text mentioning pdfaid attributes must not satisfy PDF/A check"
        );

        let text_only_pdfua = "<x:xmpmeta><rdf:RDF><rdf:Description dc:title=\"pdfuaid:part='1'\"><dc:description>pdfuaid:part=\"1\"</dc:description></rdf:Description></rdf:RDF></x:xmpmeta>";
        let (text_pdfua_ok, _) = check_pdfua_xmp(Some(text_only_pdfua));
        assert!(
            !text_pdfua_ok,
            "plain text or another attribute value mentioning pdfuaid:part must not satisfy PDF/UA check"
        );
    }

    #[test]
    fn pdfua_figure_alt_requires_form_xobject_stm_match_and_fails_closed_on_deep_forms() {
        // 1. Page struct element references page MCID 0 (no /Stm), while image sits inside Form
        // XObject 5 0 R under /Figure << /MCID 0 >> BDC. Page MCID 0 must not satisfy Form MCID 0.
        let form_stream = "/Figure << /MCID 0 >> BDC /Im1 Do EMC";
        let form_obj = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /XObject << /Im1 6 0 R >> >> /Length {} >>\nstream\n{form_stream}\nendstream",
            form_stream.len()
        );
        let mismatched_pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Fm1 5 0 R >> >> /Contents 4 0 R >>",
                "<< /Length 7 >>\nstream\n/Fm1 Do\nendstream",
                &form_obj,
                "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [8 0 R] >>",
                "<< /Type /StructElem /S /Figure /Alt (Page only) /P 7 0 R /Pg 3 0 R /K [0] >>",
            ],
            "",
            true,
        );
        let mismatched_rep = check_pdf_compliance(&mismatched_pdf, ComplianceStandard::PdfUa1);
        assert!(
            mismatched_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && !c.passed),
            "page-stream MCID 0 must not satisfy Form XObject MCID 0:\n{}",
            mismatched_rep.format_human()
        );

        // 2. Paired positive where /MCR explicitly binds /Stm 5 0 R passes pdfua.figure_alt.
        let matched_pdf = build_minimal_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Fm1 5 0 R >> >> /Contents 4 0 R >>",
                "<< /Length 7 >>\nstream\n/Fm1 Do\nendstream",
                &form_obj,
                "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
                "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [8 0 R] >>",
                "<< /Type /StructElem /S /Figure /Alt (Form figure) /P 7 0 R /K [<< /Type /MCR /Pg 3 0 R /Stm 5 0 R /MCID 0 >>] >>",
            ],
            "",
            true,
        );
        let matched_rep = check_pdf_compliance(&matched_pdf, ComplianceStandard::PdfUa1);
        assert!(
            matched_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && c.passed),
            "Form XObject /Figure MCID with matching /Stm must pass:\n{}",
            matched_rep.format_human()
        );

        // 3. Nested Form XObjects exceeding MAX_XOBJECT_DEPTH must fail closed.
        let depth_chain = MAX_XOBJECT_DEPTH + 2;
        let struct_root_id = 5 + depth_chain + 1;
        let mut objs: Vec<String> = Vec::new();
        objs.push(format!(
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot {struct_root_id} 0 R >>"
        ));
        objs.push("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned());
        objs.push(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
        );
        objs.push("<< /Length 7 >>\nstream\n/Fm0 Do\nendstream".to_owned());
        for level in 0..depth_chain {
            let next_id = 5 + level + 1;
            if level + 1 < depth_chain {
                let next_name = format!("Fm{}", level + 1);
                let body = format!("/{next_name} Do");
                objs.push(format!(
                    "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /XObject << /{next_name} {next_id} 0 R >> >> /Length {} >>\nstream\n{body}\nendstream",
                    body.len()
                ));
            } else {
                objs.push(format!(
                    "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /XObject << /Im1 {next_id} 0 R >> >> /Length 7 >>\nstream\n/Im1 Do\nendstream"
                ));
            }
        }
        objs.push(
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream".to_owned(),
        );
        objs.push("<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [] >>".to_owned());
        let obj_refs: Vec<&str> = objs.iter().map(String::as_str).collect();
        let deep_pdf = build_minimal_pdf(&obj_refs, "", true);
        let deep_rep = check_pdf_compliance(&deep_pdf, ComplianceStandard::PdfUa1);
        assert!(
            deep_rep
                .checks
                .iter()
                .any(|c| c.id == "pdfua.figure_alt" && !c.passed),
            "Form XObject nesting past MAX_XOBJECT_DEPTH must fail closed:\n{}",
            deep_rep.format_human()
        );
    }
}

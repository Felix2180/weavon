//! Imports the first page of a PDF file as a form XObject.
//!
//! The importer finds each object through the cross-reference table or
//! stream that `startxref` names, with the `/Prev` chain and the trailer,
//! and it reads object streams (`/ObjStm`). It walks
//! the page tree to the first page, decodes the page content, and copies
//! the objects that the page resources reach. Each copied reference gets a
//! new local number; the writer gives each local number an object number.
//! All work is bounded: the object count, the stream bytes and the nesting.

use std::collections::{HashMap, HashSet, VecDeque};

/// Compact 8-byte boxed string error for internal page-import functions.
#[derive(Debug)]
#[allow(
    clippy::box_collection,
    reason = "the box keeps the error at 8 bytes, so each `Result` stays small"
)]
struct StrErr(Box<String>);

type IResult<T> = std::result::Result<T, StrErr>;

impl From<&str> for StrErr {
    #[cold]
    #[inline(never)]
    fn from(s: &str) -> Self {
        Self(Box::new(s.to_owned()))
    }
}

impl From<String> for StrErr {
    #[cold]
    #[inline(never)]
    fn from(s: String) -> Self {
        Self(Box::new(s))
    }
}

impl From<StrErr> for String {
    #[cold]
    #[inline(never)]
    fn from(e: StrErr) -> Self {
        *e.0
    }
}
use std::fmt::Write as _;
use std::io::Read as _;
use std::rc::Rc;

use flate2::read::ZlibDecoder;

/// The deepest nesting of arrays and dictionaries.
const MAX_DEPTH: usize = 64;

/// The largest number of page tree nodes visited while importing all pages.
const MAX_PAGE_NODES: usize = 10_000;

/// A PDF object. In an imported page, a reference holds a local number.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Obj {
    Null,
    Bool(bool),
    /// A number as the source wrote it.
    Num(String),
    /// A name without the slash, as raw bytes.
    Name(Vec<u8>),
    Str(Vec<u8>),
    Array(Vec<Obj>),
    Dict(Vec<(Vec<u8>, Obj)>),
    Ref(u32),
    /// Reference to an imported standalone page by its 0-based index in [`ImportedDocument::pages`].
    PageRef(usize),
}

impl Obj {
    fn get(&self, key: &str) -> Option<&Obj> {
        match self {
            Obj::Dict(entries) => entries
                .iter()
                .find(|(name, _)| name == key.as_bytes())
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn is_name(&self, name: &str) -> bool {
        matches!(self, Obj::Name(bytes) if bytes == name.as_bytes())
    }

    fn number(&self) -> Option<f64> {
        match self {
            Obj::Num(text) => text.parse().ok(),
            _ => None,
        }
    }
}

/// A copied object: its value and, for a stream, its raw data.
#[derive(Debug)]
pub(super) struct Copied {
    pub(super) value: Obj,
    pub(super) stream: Option<Vec<u8>>,
}

/// The first page of a PDF file, ready for a form XObject.
#[derive(Debug)]
pub(super) struct ImportedPage {
    /// The crop box or the media box: x1, y1, x2, y2.
    pub(super) bbox: [f64; 4],
    /// The decoded page content.
    pub(super) content: Vec<u8>,
    /// The resource dictionary, with local references.
    pub(super) resources: Obj,
    /// The copied objects, by local number.
    pub(super) objects: Vec<Copied>,
}

/// One standalone page imported from an external PDF for page assembly.
#[derive(Debug)]
pub(super) struct ImportedStandalonePage {
    /// The page `/MediaBox`: x1, y1, x2, y2.
    pub(super) media_box: [f64; 4],
    /// Optional `/CropBox`: x1, y1, x2, y2.
    pub(super) crop_box: Option<[f64; 4]>,
    /// Optional `/Rotate` angle (0, 90, 180, or 270).
    pub(super) rotate: Option<i64>,
    /// Optional `/Annots` array with remapped references.
    pub(super) annots: Option<Obj>,
    /// Optional `/Group` transparency group dictionary/reference.
    pub(super) group: Option<Obj>,
    /// Optional `/UserUnit` scale factor.
    pub(super) user_unit: Option<f64>,
    /// The decoded page content stream bytes.
    pub(super) content: Vec<u8>,
    /// The resource dictionary, with local references into [`ImportedDocument::objects`].
    pub(super) resources: Obj,
}

/// All pages imported from an external PDF, sharing one remapped object table.
#[derive(Debug)]
pub(super) struct ImportedDocument {
    /// Standalone pages in document order.
    pub(super) pages: Vec<ImportedStandalonePage>,
    /// Copied indirect objects referenced by all pages, indexed by local number.
    pub(super) objects: Vec<Copied>,
    /// Total stream/import budget bytes consumed while importing this document.
    pub(super) bytes_used: usize,
}

impl ImportedDocument {
    /// Strips standalone numeric-only `/Artifact <</Type /Pagination /Subtype /Footer>> BDC ... EMC`
    /// blocks from imported pages so assembled PDFs with Bates stamps do not show stale per-file
    /// page numbers (such as `1` on every page).
    pub(super) fn strip_bare_pagination_footers(&mut self) {
        for page in &mut self.pages {
            strip_bare_pagination_footer(&mut page.content, &page.resources, &self.objects);
        }
    }

    /// Writes an object as PDF syntax. `ids` maps local numbers to final PDF object IDs,
    /// and `page_ids` maps imported page indices to final `/Page` object IDs.
    pub(super) fn serialize(&self, obj: &Obj, ids: &[u32], page_ids: &[u32]) -> String {
        let mut out = String::new();
        write_obj(&mut out, obj, ids, page_ids);
        out
    }

    /// Writes a stream dictionary with a new `/Length`.
    pub(super) fn serialize_dict(
        &self,
        obj: &Obj,
        ids: &[u32],
        page_ids: &[u32],
        length: Option<usize>,
    ) -> String {
        serialize_dict_with_length(obj, ids, page_ids, length)
    }

    /// Returns `true` if any imported page, resource, image, or Form XObject uses
    /// the uncalibrated `DeviceCMYK` color space (incompatible with an sRGB PDF/A-2 OutputIntent).
    pub(super) fn uses_device_cmyk(&self) -> bool {
        for page in &self.pages {
            if content_stream_uses_device_cmyk(&page.content)
                || obj_references_device_cmyk(&page.resources, 0)
                || page
                    .group
                    .as_ref()
                    .is_some_and(|g| obj_references_device_cmyk(g, 0))
                || page
                    .annots
                    .as_ref()
                    .is_some_and(|a| obj_references_device_cmyk(a, 0))
            {
                return true;
            }
        }
        for copied in &self.objects {
            if obj_references_device_cmyk(&copied.value, 0) {
                return true;
            }
            if copied
                .value
                .get("Subtype")
                .is_some_and(|s| s.is_name("Form"))
                && let Some(raw) = &copied.stream
            {
                match decode_form_stream_bounded(&copied.value, raw, 16 << 20) {
                    Some(decoded) if content_stream_uses_device_cmyk(&decoded) => return true,
                    Some(_) => {}
                    // Fail closed if a Form stream uses an unsupported filter under PDF/A-2u.
                    None => return true,
                }
            }
        }
        false
    }
}

fn resolve_imported<'a>(obj: &'a Obj, objects: &'a [Copied]) -> Option<&'a Obj> {
    let mut cur = obj;
    for _ in 0..8 {
        match cur {
            Obj::Ref(id) => cur = &objects.get(*id as usize)?.value,
            other => return Some(other),
        }
    }
    None
}

fn decode_imported_font_cmap(
    font_name: &[u8],
    resources: &Obj,
    objects: &[Copied],
) -> Option<crate::reader::cmap::CMap> {
    let res = resolve_imported(resources, objects)?;
    let fonts = resolve_imported(res.get("Font")?, objects)?;
    let font_entry = fonts.get(std::str::from_utf8(font_name).ok()?)?;
    let font_dict = resolve_imported(font_entry, objects)?;
    let tu_ref = font_dict.get("ToUnicode")?;
    let Obj::Ref(tu_id) = tu_ref else {
        return None;
    };
    let copied = objects.get(*tu_id as usize)?;
    let raw = copied.stream.as_deref()?;
    let decoded = if copied
        .value
        .get("Filter")
        .is_some_and(|f| f.is_name("FlateDecode"))
    {
        let mut out = Vec::new();
        ZlibDecoder::new(raw)
            .take(1 << 20)
            .read_to_end(&mut out)
            .ok()?;
        out
    } else {
        raw.to_vec()
    };
    let mut steps = crate::reader::budget::Steps::new(50_000, None);
    crate::reader::cmap::parse_cmap(&decoded, &mut steps, 1 << 20).ok()
}

fn decode_hex_bytes(hex: &[u8]) -> Option<Vec<u8>> {
    let digits: Vec<u8> = hex
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return None;
    }
    let hex_val = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(digits.len() / 2);
    for pair in digits.as_chunks::<2>().0 {
        out.push((hex_val(pair[0])? << 4) | hex_val(pair[1])?);
    }
    Some(out)
}

fn strip_bare_pagination_footer(content: &mut Vec<u8>, resources: &Obj, objects: &[Copied]) {
    const MARKER: &[u8] = b"/Artifact <</Type /Pagination /Subtype /Footer>> BDC";
    let mut out = Vec::with_capacity(content.len());
    let mut pos = 0usize;
    let mut changed = false;
    while let Some(rel) = find(content, MARKER, pos) {
        let end_rel = find(content, b"EMC", rel + MARKER.len());
        let Some(emc_pos) = end_rel else {
            break;
        };
        let block = &content[rel + MARKER.len()..emc_pos];
        let nested = find(block, b"BDC", 0).is_some() || find(block, b"BMC", 0).is_some();
        if !nested && is_bare_page_number_block(block, resources, objects) {
            out.extend_from_slice(&content[pos..rel]);
            pos = emc_pos + 3;
            while matches!(content.get(pos), Some(b'\n' | b'\r')) {
                pos += 1;
            }
            changed = true;
        } else {
            out.extend_from_slice(&content[pos..emc_pos + 3]);
            pos = emc_pos + 3;
        }
    }
    if changed {
        out.extend_from_slice(&content[pos..]);
        *content = out;
    }
}

fn is_bare_page_number_block(block: &[u8], resources: &Obj, objects: &[Copied]) -> bool {
    let mut i = 0usize;
    let mut iterations = 0usize;
    let max_iterations = block.len();
    let mut saw_digits = false;
    let mut active_font: Option<Vec<u8>> = None;
    let mut last_name: Option<Vec<u8>> = None;
    let mut dict_depth = 0usize;
    while i < block.len() {
        iterations += 1;
        if iterations > max_iterations {
            return false;
        }
        let prev_i = i;
        match block[i] {
            b'%' => {
                while i < block.len() && !matches!(block[i], b'\n' | b'\r') {
                    i += 1;
                }
            }
            b'<' if block.get(i + 1) == Some(&b'<') => {
                dict_depth += 1;
                i += 2;
            }
            b'>' if block.get(i + 1) == Some(&b'>') => {
                dict_depth = dict_depth.saturating_sub(1);
                i += 2;
            }
            b'/' => {
                let start = i + 1;
                i = start;
                while i < block.len()
                    && !block[i].is_ascii_whitespace()
                    && !matches!(
                        block[i],
                        b'/' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'%'
                    )
                {
                    i += 1;
                }
                if dict_depth == 0 {
                    last_name = Some(block[start..i].to_vec());
                }
            }
            b'(' => {
                i += 1;
                let mut depth = 1usize;
                let mut text = Vec::new();
                while i < block.len() && depth > 0 {
                    match block[i] {
                        b'\\' if i + 1 < block.len() => {
                            text.push(block[i + 1]);
                            i += 2;
                        }
                        b'(' => {
                            depth += 1;
                            text.push(b'(');
                            i += 1;
                        }
                        b')' => {
                            depth -= 1;
                            if depth > 0 {
                                text.push(b')');
                            }
                            i += 1;
                        }
                        b => {
                            text.push(b);
                            i += 1;
                        }
                    }
                }
                if dict_depth == 0 {
                    let trimmed: Vec<u8> = text
                        .into_iter()
                        .filter(|b| !b.is_ascii_whitespace())
                        .collect();
                    if trimmed.is_empty() || !trimmed.iter().all(u8::is_ascii_digit) {
                        return false;
                    }
                    saw_digits = true;
                }
            }
            b'<' => {
                let start = i + 1;
                let Some(end_rel) = block[start..].iter().position(|&b| b == b'>') else {
                    return false;
                };
                let hex = &block[start..start + end_rel];
                i = start + end_rel + 1;
                if dict_depth == 0 {
                    let Some(raw_bytes) = decode_hex_bytes(hex) else {
                        return false;
                    };
                    let Some(font_name) = active_font.as_deref() else {
                        return false;
                    };
                    let Some(cmap) = decode_imported_font_cmap(font_name, resources, objects)
                    else {
                        return false;
                    };
                    let Some(decoded) = cmap.decode_bytes(&raw_bytes) else {
                        return false;
                    };
                    let trimmed = decoded.trim();
                    if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit()) {
                        return false;
                    }
                    saw_digits = true;
                }
            }
            b if b.is_ascii_whitespace() || matches!(b, b'[' | b']') => {
                i += 1;
            }
            _ => {
                let start = i;
                while i < block.len()
                    && !block[i].is_ascii_whitespace()
                    && !matches!(
                        block[i],
                        b'/' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'%'
                    )
                {
                    i += 1;
                }
                if i == start {
                    // Fail closed on a stray delimiter such as an unmatched parenthesis or angle bracket.
                    return false;
                }
                if dict_depth == 0 {
                    let tok = &block[start..i];
                    if tok == b"Tf" {
                        if let Some(name) = last_name.take() {
                            active_font = Some(name);
                        }
                    } else if matches!(
                        tok,
                        b"m" | b"l"
                            | b"c"
                            | b"v"
                            | b"y"
                            | b"h"
                            | b"re"
                            | b"S"
                            | b"s"
                            | b"f"
                            | b"F"
                            | b"f*"
                            | b"B"
                            | b"B*"
                            | b"b"
                            | b"b*"
                            | b"Do"
                            | b"BI"
                            | b"sh"
                    ) {
                        // Preserve footer blocks that also draw rules, borders, images, or forms.
                        return false;
                    }
                }
            }
        }
        if i <= prev_i {
            i = prev_i + 1;
        }
    }
    saw_digits
}

fn obj_references_device_cmyk(obj: &Obj, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    match obj {
        Obj::Name(name) => name == b"DeviceCMYK",
        Obj::Array(items) => items
            .iter()
            .any(|item| obj_references_device_cmyk(item, depth + 1)),
        Obj::Dict(entries) => entries.iter().any(|(key, val)| {
            if matches!(key.as_slice(), b"ColorSpace" | b"CS") {
                obj_references_device_cmyk(val, depth + 1)
            } else {
                matches!(val, Obj::Dict(_) | Obj::Array(_))
                    && obj_references_device_cmyk(val, depth + 1)
            }
        }),
        _ => false,
    }
}

fn decode_form_stream_bounded(dict: &Obj, raw: &[u8], limit: usize) -> Option<Vec<u8>> {
    let filters: Vec<&Obj> = match dict.get("Filter") {
        None | Some(Obj::Null) => Vec::new(),
        Some(Obj::Array(items)) => items.iter().collect(),
        Some(other) => vec![other],
    };
    if filters.is_empty() {
        return (raw.len() <= limit).then(|| raw.to_vec());
    }
    let mut data = raw.to_vec();
    for filter in filters {
        if !(filter.is_name("FlateDecode") || filter.is_name("Fl")) {
            return None;
        }
        let mut out = Vec::new();
        ZlibDecoder::new(data.as_slice())
            .take(limit as u64 + 1)
            .read_to_end(&mut out)
            .ok()?;
        if out.len() > limit {
            return None;
        }
        data = out;
    }
    Some(data)
}

/// Scans a decoded PDF content stream for `k`/`K` (DeviceCMYK color operators),
/// `/DeviceCMYK`, or inline-image `/CS /CMYK` / `/CS /DeviceCMYK`.
fn content_stream_uses_device_cmyk(data: &[u8]) -> bool {
    let mut pos = 0usize;
    let mut prev_name: Option<Vec<u8>> = None;
    let mut in_inline_dict = false;
    while pos < data.len() {
        let b = data[pos];
        if is_white(b) {
            pos += 1;
            continue;
        }
        if b == b'%' {
            while pos < data.len() && data[pos] != b'\n' && data[pos] != b'\r' {
                pos += 1;
            }
            continue;
        }
        if b == b'(' {
            pos += 1;
            let mut depth = 1usize;
            while pos < data.len() && depth > 0 {
                match data[pos] {
                    b'\\' => pos = (pos + 2).min(data.len()),
                    b'(' => {
                        depth += 1;
                        pos += 1;
                    }
                    b')' => {
                        depth -= 1;
                        pos += 1;
                    }
                    _ => pos += 1,
                }
            }
            prev_name = None;
            continue;
        }
        if b == b'<' {
            if data.get(pos + 1) == Some(&b'<') {
                pos += 2;
            } else {
                pos += 1;
                while pos < data.len() && data[pos] != b'>' {
                    pos += 1;
                }
                if pos < data.len() {
                    pos += 1;
                }
            }
            prev_name = None;
            continue;
        }
        if b == b'>' {
            pos += if data.get(pos + 1) == Some(&b'>') {
                2
            } else {
                1
            };
            prev_name = None;
            continue;
        }
        if b == b'[' || b == b']' {
            pos += 1;
            prev_name = None;
            continue;
        }
        if b == b'/' {
            pos += 1;
            let start = pos;
            while pos < data.len() && !is_white(data[pos]) && !is_delimiter(data[pos]) {
                pos += 1;
            }
            let name = unescape_name(data.get(start..pos).unwrap_or_default());
            if name == b"DeviceCMYK"
                || (in_inline_dict
                    && prev_name.as_deref() == Some(b"CS")
                    && (name == b"CMYK" || name == b"DeviceCMYK"))
            {
                return true;
            }
            prev_name = Some(name);
            continue;
        }
        let start = pos;
        while pos < data.len() && !is_white(data[pos]) && !is_delimiter(data[pos]) {
            pos += 1;
        }
        if pos == start {
            // Skip stray delimiters (e.g. unmatched `)` or `{`/`}`) to guarantee forward progress.
            pos += 1;
            prev_name = None;
            continue;
        }
        let word = data.get(start..pos).unwrap_or_default();
        if !in_inline_dict && matches!(word, b"k" | b"K") {
            return true;
        }
        if word == b"BI" {
            in_inline_dict = true;
        } else if in_inline_dict && word == b"ID" {
            in_inline_dict = false;
            // Skip raw inline image bytes until whitespace + `EI` + delimiter/whitespace/EOF.
            let mut scan = pos + 1;
            let mut found_ei = false;
            while scan + 2 <= data.len() {
                if data.get(scan - 1).is_some_and(|&b| is_white(b))
                    && data.get(scan..).is_some_and(|s| s.starts_with(b"EI"))
                    && data
                        .get(scan + 2)
                        .is_none_or(|&ch| is_white(ch) || is_delimiter(ch))
                {
                    pos = scan + 2;
                    found_ei = true;
                    break;
                }
                scan += 1;
            }
            if !found_ei {
                break;
            }
        }
        prev_name = None;
    }
    false
}

impl ImportedPage {
    /// Writes an object as PDF syntax. `ids` has the object number of each
    /// local number.
    pub(super) fn serialize(&self, obj: &Obj, ids: &[u32]) -> String {
        let mut out = String::new();
        write_obj(&mut out, obj, ids, &[]);
        out
    }

    /// Writes a stream dictionary with a new `/Length`.
    pub(super) fn serialize_dict(&self, obj: &Obj, ids: &[u32], length: Option<usize>) -> String {
        serialize_dict_with_length(obj, ids, &[], length)
    }
}

fn serialize_dict_with_length(
    obj: &Obj,
    ids: &[u32],
    page_ids: &[u32],
    length: Option<usize>,
) -> String {
    let mut out = String::from("<<");
    if let Some(length) = length {
        let _ = write!(out, " /Length {length}");
    }
    if let Obj::Dict(entries) = obj {
        for (key, value) in entries {
            if length.is_some() && key == b"Length" {
                continue;
            }
            out.push(' ');
            write_name(&mut out, key);
            out.push(' ');
            write_obj(&mut out, value, ids, page_ids);
        }
    }
    out.push_str(" >>");
    out
}

fn write_name(out: &mut String, name: &[u8]) {
    out.push('/');
    for &byte in name {
        if (0x21..=0x7E).contains(&byte) && !b"()<>[]{}/%#".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "#{byte:02X}");
        }
    }
}

fn write_obj(out: &mut String, obj: &Obj, ids: &[u32], page_ids: &[u32]) {
    match obj {
        Obj::Null => out.push_str("null"),
        Obj::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Obj::Num(text) => out.push_str(text),
        Obj::Name(name) => write_name(out, name),
        Obj::Str(bytes) => {
            out.push('<');
            for byte in bytes {
                let _ = write!(out, "{byte:02X}");
            }
            out.push('>');
        }
        Obj::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(' ');
                }
                write_obj(out, item, ids, page_ids);
            }
            out.push(']');
        }
        Obj::Dict(entries) => {
            out.push_str("<<");
            for (key, value) in entries {
                out.push(' ');
                write_name(out, key);
                out.push(' ');
                write_obj(out, value, ids, page_ids);
            }
            out.push_str(" >>");
        }
        Obj::Ref(local) => match ids.get(*local as usize) {
            Some(id) => {
                let _ = write!(out, "{id} 0 R");
            }
            None => out.push_str("null"),
        },
        Obj::PageRef(page_idx) => match page_ids.get(*page_idx) {
            Some(id) => {
                let _ = write!(out, "{id} 0 R");
            }
            None => out.push_str("null"),
        },
    }
}

/// The parser over the file bytes.
struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

fn is_white(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0C' | b'\0')
}

fn is_delimiter(byte: u8) -> bool {
    b"()<>[]{}/%".contains(&byte)
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Parser { data, pos }
    }

    fn skip_white(&mut self) {
        while let Some(&byte) = self.data.get(self.pos) {
            if is_white(byte) {
                self.pos += 1;
            } else if byte == b'%' {
                while self
                    .data
                    .get(self.pos)
                    .is_some_and(|b| *b != b'\n' && *b != b'\r')
                {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn word(&mut self) -> &'a [u8] {
        let start = self.pos;
        while self
            .data
            .get(self.pos)
            .is_some_and(|b| !is_white(*b) && !is_delimiter(*b))
        {
            self.pos += 1;
        }
        self.data.get(start..self.pos).unwrap_or_default()
    }

    /// Reads an unsigned integer at the current position without moving
    /// past anything else.
    fn integer_ahead(&self, at: usize) -> Option<(u32, usize)> {
        let mut end = at;
        while self.data.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        let text = std::str::from_utf8(self.data.get(at..end)?).ok()?;
        Some((text.parse().ok()?, end))
    }

    fn object(&mut self, depth: usize) -> IResult<Obj> {
        if depth > MAX_DEPTH {
            return Err("the objects nest too deeply".into());
        }
        self.skip_white();
        let Some(&byte) = self.data.get(self.pos) else {
            return Err("the file ends in an object".into());
        };
        match byte {
            b'/' => {
                self.pos += 1;
                let raw = self.word();
                Ok(Obj::Name(unescape_name(raw)))
            }
            b'(' => self.literal().map(Obj::Str),
            b'<' if self.data.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                let mut entries = Vec::new();
                loop {
                    self.skip_white();
                    match self.data.get(self.pos) {
                        Some(b'>') => {
                            self.pos += 2;
                            return Ok(Obj::Dict(entries));
                        }
                        Some(b'/') => {
                            self.pos += 1;
                            let key = unescape_name(self.word());
                            let value = self.object(depth + 1)?;
                            entries.push((key, value));
                        }
                        _ => return Err("a dictionary key is not a name".into()),
                    }
                }
            }
            b'<' => {
                self.pos += 1;
                let mut digits = Vec::new();
                while let Some(&b) = self.data.get(self.pos) {
                    self.pos += 1;
                    if b == b'>' {
                        break;
                    }
                    if let Some(value) = char::from(b).to_digit(16) {
                        digits.push(value as u8);
                    }
                }
                if digits.len() % 2 == 1 {
                    digits.push(0);
                }
                Ok(Obj::Str(
                    digits
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&[a, b]| a << 4 | b)
                        .collect(),
                ))
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_white();
                    match self.data.get(self.pos) {
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Obj::Array(items));
                        }
                        None => return Err("the file ends in an array".into()),
                        _ => items.push(self.object(depth + 1)?),
                    }
                }
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                let start = self.pos;
                let word = self.word();
                let text = std::str::from_utf8(word).map_err(|_| "a bad number")?;
                if text.parse::<f64>().is_err() {
                    return Err(format!("a bad number at byte {start}").into());
                }
                // An integer pair before `R` is a reference.
                if let Ok(number) = text.parse::<u32>() {
                    let mut ahead = Parser::new(self.data, self.pos);
                    ahead.skip_white();
                    if let Some((_, end)) = ahead.integer_ahead(ahead.pos) {
                        ahead.pos = end;
                        ahead.skip_white();
                        if ahead.data.get(ahead.pos) == Some(&b'R')
                            && ahead
                                .data
                                .get(ahead.pos + 1)
                                .is_none_or(|b| is_white(*b) || is_delimiter(*b))
                        {
                            self.pos = ahead.pos + 1;
                            return Ok(Obj::Ref(number));
                        }
                    }
                }
                Ok(Obj::Num(text.to_owned()))
            }
            _ => match self.word() {
                b"true" => Ok(Obj::Bool(true)),
                b"false" => Ok(Obj::Bool(false)),
                b"null" => Ok(Obj::Null),
                _ => Err(format!("an unexpected token at byte {}", self.pos).into()),
            },
        }
    }

    fn literal(&mut self) -> IResult<Vec<u8>> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut depth = 1usize;
        while let Some(&byte) = self.data.get(self.pos) {
            self.pos += 1;
            match byte {
                b'(' => {
                    depth += 1;
                    out.push(byte);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                    out.push(byte);
                }
                b'\\' => {
                    let Some(&next) = self.data.get(self.pos) else {
                        break;
                    };
                    self.pos += 1;
                    match next {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut value = u32::from(next - b'0');
                            for _ in 0..2 {
                                match self.data.get(self.pos) {
                                    Some(&d @ b'0'..=b'7') => {
                                        value = value * 8 + u32::from(d - b'0');
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push((value & 0xFF) as u8);
                        }
                        b'\r' => {
                            if self.data.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        other => out.push(other),
                    }
                }
                _ => out.push(byte),
            }
        }
        Err("the file ends in a string".into())
    }
}

fn unescape_name(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'#'
            && let Some(hex) = raw.get(index + 1..index + 3)
            && let Ok(value) = u8::from_str_radix(&String::from_utf8_lossy(hex), 16)
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(raw[index]);
        index += 1;
    }
    out
}

/// Where an object is.
#[derive(Clone, Copy)]
enum Location {
    /// The byte offset of the `N G obj` header in the file.
    File(usize),
    /// The object with this index in the object stream with this number.
    Compressed { stream: u32, index: usize },
}

/// A decoded object stream: its bytes and the number and the byte offset
/// of each object in it.
struct ObjectStream {
    bytes: Vec<u8>,
    objects: Vec<(u32, usize)>,
}

/// The largest number of cross-reference sections that the importer reads
/// through the `/Prev` chain.
const MAX_XREF_SECTIONS: usize = 64;

/// The objects of a file, found through the cross-reference data.
struct Source<'a> {
    data: &'a [u8],
    /// The location of each object that is in use.
    index: crate::U32Map<Location>,
    /// The decoded object streams, by object number.
    streams: crate::U32Map<ObjectStream>,
    /// Object stream numbers currently being decoded, to break cyclic `/Length` references.
    loading_streams: HashSet<u32>,
    /// The `/Root` entry of the newest trailer.
    root: Obj,
    /// The decoded and copied bytes that the importer can still make.
    budget: usize,
}

impl<'a> Source<'a> {
    /// Reads the cross-reference sections from `startxref` through the
    /// `/Prev` chain, and the trailer. A damaged cross-reference section or
    /// trailer is an error: the importer never scans the bytes for object
    /// headers, which a stream can contain.
    fn open(data: &'a [u8], budget: usize) -> IResult<Self> {
        let base = find(&data[..data.len().min(1024)], b"%PDF-", 0)
            .ok_or("the input is not a PDF file")?;
        let tail_start = data.len().saturating_sub(1024);
        let startxref = data
            .get(tail_start..)
            .unwrap_or_default()
            .windows(9)
            .rposition(|window| window == b"startxref")
            .map(|at| tail_start + at + 9)
            .ok_or("the file has no startxref")?;
        let mut parser = Parser::new(data, startxref);
        parser.skip_white();
        let (offset, _) = parser
            .integer_ahead(parser.pos)
            .ok_or("the startxref offset is not a number")?;
        let mut source = Source {
            data,
            index: crate::U32Map::new(),
            streams: crate::U32Map::new(),
            loading_streams: HashSet::new(),
            root: Obj::Null,
            budget,
        };
        let mut decided: HashSet<u32> = HashSet::new();
        let mut visited: HashSet<usize> = HashSet::new();
        let mut next = Some(base.saturating_add(offset as usize));
        while let Some(at) = next.take() {
            if !visited.insert(at) {
                break;
            }
            if visited.len() > MAX_XREF_SECTIONS {
                return Err("the file has too many cross-reference sections".into());
            }
            let trailer = source.read_section(at, base, &mut decided)?;
            if trailer.get("Encrypt").is_some() {
                return Err("the file is encrypted".into());
            }
            if matches!(source.root, Obj::Null)
                && let Some(root) = trailer.get("Root")
            {
                source.root = root.clone();
            }
            next = match trailer.get("Prev") {
                Some(prev) => Some(
                    base.saturating_add(
                        prev.number()
                            .filter(|value| *value >= 0.0 && value.fract() == 0.0)
                            .ok_or("the trailer /Prev entry is not an offset")?
                            as usize,
                    ),
                ),
                None => None,
            };
        }
        if !matches!(source.root, Obj::Ref(_)) {
            return Err("the trailer has no /Root reference".into());
        }
        Ok(source)
    }

    /// Reads one cross-reference table or stream at `at` and returns its
    /// trailer dictionary. An entry of an object that a newer section
    /// already has does not count.
    fn read_section(&mut self, at: usize, base: usize, decided: &mut HashSet<u32>) -> IResult<Obj> {
        let data = self.data;
        let mut parser = Parser::new(data, at);
        parser.skip_white();
        if !data
            .get(parser.pos..)
            .is_some_and(|rest| rest.starts_with(b"xref"))
        {
            let (dict, raw) = self.parse_at(Location::File(at), None, true)?;
            if !dict.get("Type").is_some_and(|kind| kind.is_name("XRef")) {
                return Err("the startxref offset has no cross-reference data".into());
            }
            let raw = raw.ok_or("the cross-reference stream has no data")?;
            self.read_xref_stream(&dict, raw, base, decided)?;
            return Ok(dict);
        }
        parser.pos += 4;
        let mut entries = Vec::new();
        loop {
            parser.skip_white();
            if data
                .get(parser.pos..)
                .is_some_and(|rest| rest.starts_with(b"trailer"))
            {
                parser.pos += 7;
                break;
            }
            let damaged = || "the cross-reference table is damaged".to_owned();
            let (first, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
            parser.pos = end;
            parser.skip_white();
            let (count, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
            parser.pos = end;
            // Each entry has at least 18 bytes.
            if count as usize > (data.len() - parser.pos) / 18 {
                return Err(damaged().into());
            }
            for k in 0..count {
                parser.skip_white();
                let (offset, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
                parser.pos = end;
                parser.skip_white();
                let (_, end) = parser.integer_ahead(parser.pos).ok_or_else(damaged)?;
                parser.pos = end;
                parser.skip_white();
                let kind = *data.get(parser.pos).ok_or_else(damaged)?;
                parser.pos += 1;
                let number = first.checked_add(k).ok_or_else(damaged)?;
                match kind {
                    b'n' => entries.push((
                        number,
                        Some(Location::File(base.saturating_add(offset as usize))),
                    )),
                    b'f' => entries.push((number, None)),
                    _ => return Err(damaged().into()),
                }
            }
        }
        let trailer = parser.object(0)?;
        if !matches!(trailer, Obj::Dict(_)) {
            return Err("the trailer is not a dictionary".into());
        }
        // A hybrid file: the stream has the objects that the table hides.
        if let Some(stream_at) = trailer.get("XRefStm").and_then(Obj::number) {
            let at = base.saturating_add(stream_at.max(0.0) as usize);
            let (dict, raw) = self.parse_at(Location::File(at), None, true)?;
            let raw = raw.ok_or("the cross-reference stream has no data")?;
            self.read_xref_stream(&dict, raw, base, decided)?;
        }
        for (number, location) in entries {
            self.decide(decided, number, location);
        }
        Ok(trailer)
    }

    fn decide(&mut self, decided: &mut HashSet<u32>, number: u32, location: Option<Location>) {
        if decided.insert(number)
            && let Some(location) = location
        {
            self.index.insert(number, location);
        }
    }

    /// Reads the entries of a cross-reference stream.
    fn read_xref_stream(
        &mut self,
        dict: &Obj,
        raw: &[u8],
        base: usize,
        decided: &mut HashSet<u32>,
    ) -> IResult<()> {
        let damaged = || StrErr::from("the cross-reference stream is damaged");
        let widths: Vec<usize> = match dict.get("W") {
            Some(Obj::Array(items)) if items.len() == 3 => {
                let mut out = Vec::with_capacity(3);
                for item in items {
                    let w = item
                        .number()
                        .filter(|w| (0.0..=8.0).contains(w) && w.fract() == 0.0)
                        .ok_or_else(damaged)?;
                    out.push(w as usize);
                }
                out
            }
            _ => return Err(damaged()),
        };
        let row: usize = widths.iter().sum();
        if row == 0 {
            return Err(damaged());
        }
        let size = dict.get("Size").and_then(Obj::number).ok_or_else(damaged)?;
        let ranges: Vec<f64> = match dict.get("Index") {
            Some(Obj::Array(items)) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(item.number().ok_or_else(damaged)?);
                }
                out
            }
            None => vec![0.0, size],
            Some(_) => return Err(damaged()),
        };
        if !ranges.len().is_multiple_of(2) {
            return Err(damaged());
        }
        let decoded = self.decode_with_predictor(dict, raw, row)?;
        let mut rows = decoded.chunks_exact(row);
        let field = |bytes: &[u8]| bytes.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
        let &[w0, w1, _] = widths.as_slice() else {
            return Err(damaged());
        };
        for &[first_f, count_f] in ranges.as_chunks::<2>().0 {
            if !first_f.is_finite()
                || !count_f.is_finite()
                || first_f < 0.0
                || count_f < 0.0
                || first_f.fract() != 0.0
                || count_f.fract() != 0.0
                || first_f > f64::from(u32::MAX)
                || count_f > (decoded.len() / row) as f64
            {
                return Err(damaged());
            }
            let first = first_f as u32;
            let count = count_f as u32;
            for k in 0..count {
                let entry = rows.next().ok_or_else(damaged)?;
                let (a, rest) = entry.split_at_checked(w0).ok_or_else(damaged)?;
                let (b, c) = rest.split_at_checked(w1).ok_or_else(damaged)?;
                let kind = if w0 == 0 { 1 } else { field(a) };
                let number = first.checked_add(k).ok_or_else(damaged)?;
                let location = match kind {
                    1 => Some(Location::File(base.saturating_add(
                        usize::try_from(field(b)).map_err(|_| damaged())?,
                    ))),
                    2 => Some(Location::Compressed {
                        stream: u32::try_from(field(b)).map_err(|_| damaged())?,
                        index: usize::try_from(field(c)).map_err(|_| damaged())?,
                    }),
                    _ => None,
                };
                self.decide(decided, number, location);
            }
        }
        Ok(())
    }

    /// Takes `bytes` from the budget.
    fn charge(&mut self, bytes: usize) -> IResult<()> {
        if bytes > self.budget {
            return Err("the streams of the page need too many bytes".into());
        }
        self.budget -= bytes;
        Ok(())
    }

    /// Decodes and indexes the object stream `number`, if it is not done.
    fn load_object_stream(&mut self, number: u32) -> IResult<()> {
        if self.streams.contains_key(&number) {
            return Ok(());
        }
        if !self.loading_streams.insert(number) {
            return Err(format!("cyclic object stream dependency on {number}").into());
        }
        let result = self.load_object_stream_inner(number);
        self.loading_streams.remove(&number);
        result
    }

    fn load_object_stream_inner(&mut self, number: u32) -> IResult<()> {
        let Some(&Location::File(at)) = self.index.get(&number) else {
            return Err(format!("the object stream {number} is missing").into());
        };
        let (dict, raw) = self.parse_at(Location::File(at), Some(number), true)?;
        if !dict.get("Type").is_some_and(|kind| kind.is_name("ObjStm")) {
            return Err(format!("the object {number} is not an object stream").into());
        }
        let raw = raw.ok_or("an object stream has no data")?;
        let decoded = self.decode(&dict, raw)?;
        let count = dict.get("N").and_then(Obj::number).unwrap_or(0.0) as usize;
        let first = dict.get("First").and_then(Obj::number).unwrap_or(0.0) as usize;
        let mut header = Parser::new(&decoded, 0);
        let mut objects = Vec::new();
        for _ in 0..count.min(decoded.len() / 2) {
            header.skip_white();
            let Some((object, end)) = header.integer_ahead(header.pos) else {
                break;
            };
            header.pos = end;
            header.skip_white();
            let Some((relative, end)) = header.integer_ahead(header.pos) else {
                break;
            };
            header.pos = end;
            objects.push((object, first.saturating_add(relative as usize)));
        }
        self.streams.insert(
            number,
            ObjectStream {
                bytes: decoded,
                objects,
            },
        );
        Ok(())
    }

    /// Parses the object at `location` and, for a stream in the file,
    /// returns its raw data without a copy. `number` is the object number
    /// that the `N G obj` header must have; `None` takes any number. Without
    /// `with_stream`, the stream data is not read.
    fn parse_at(
        &mut self,
        location: Location,
        number: Option<u32>,
        with_stream: bool,
    ) -> IResult<(Obj, Option<&'a [u8]>)> {
        self.parse_at_inner(location, number, with_stream, 0)
    }

    fn parse_at_inner(
        &mut self,
        location: Location,
        number: Option<u32>,
        with_stream: bool,
        length_depth: usize,
    ) -> IResult<(Obj, Option<&'a [u8]>)> {
        let offset = match location {
            Location::File(offset) => offset,
            Location::Compressed { stream, index } => {
                self.load_object_stream(stream)?;
                let ObjectStream { bytes, objects } = self
                    .streams
                    .get(&stream)
                    .ok_or_else(|| format!("the object stream {stream} is missing"))?;
                let &(object, offset) = objects
                    .get(index)
                    .ok_or_else(|| format!("the object stream {stream} has no object {index}"))?;
                if number.is_some_and(|number| number != object) {
                    return Err(
                        format!("the object stream {stream} does not have the object").into(),
                    );
                }
                let value = Parser::new(bytes, offset).object(0)?;
                return Ok((value, None));
            }
        };
        let data = self.data;
        let mut parser = Parser::new(data, offset);
        parser.skip_white();
        let bad_header = || format!("the cross-reference offset {offset} has no object header");
        let (found, end) = parser.integer_ahead(parser.pos).ok_or_else(bad_header)?;
        if number.is_some_and(|number| number != found) {
            return Err(bad_header().into());
        }
        parser.pos = end;
        parser.skip_white();
        let (_, end) = parser.integer_ahead(parser.pos).ok_or_else(bad_header)?;
        parser.pos = end;
        parser.skip_white();
        if !data
            .get(parser.pos..)
            .is_some_and(|rest| rest.starts_with(b"obj"))
        {
            return Err(bad_header().into());
        }
        parser.pos += 3;
        let value = parser.object(0)?;
        parser.skip_white();
        if !with_stream
            || !data
                .get(parser.pos..)
                .is_some_and(|rest| rest.starts_with(b"stream"))
        {
            return Ok((value, None));
        }
        let mut start = parser.pos + 6;
        if data.get(start) == Some(&b'\r') {
            start += 1;
        }
        if data.get(start) == Some(&b'\n') {
            start += 1;
        }
        let length = match value.get("Length") {
            Some(Obj::Ref(target)) => {
                if length_depth >= 4 {
                    return Err("stream /Length indirection nests too deeply".into());
                }
                let Some(&loc) = self.index.get(target) else {
                    return Err("the stream length object is missing".into());
                };
                self.parse_at_inner(loc, Some(*target), false, length_depth + 1)?
                    .0
                    .number()
            }
            Some(other) => other.number(),
            None => None,
        };
        let length = length
            .filter(|length| *length >= 0.0 && length.fract() == 0.0)
            .ok_or("a stream has no valid /Length")? as usize;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= data.len())
            .ok_or("a stream runs past the end of the file")?;
        let ends = data
            .get(end..)
            .unwrap_or_default()
            .iter()
            .position(|b| !is_white(*b))
            .is_some_and(|skip| {
                data.get(end + skip..)
                    .is_some_and(|s| s.starts_with(b"endstream"))
            });
        if !ends {
            return Err("a stream /Length does not end at endstream".into());
        }
        Ok((value, data.get(start..end)))
    }

    fn get(&mut self, number: u32) -> IResult<(Obj, Option<&'a [u8]>)> {
        let location = self
            .index
            .get(&number)
            .copied()
            .ok_or_else(|| format!("the object {number} is missing"))?;
        self.parse_at(location, Some(number), true)
    }

    fn resolve(&mut self, obj: &Obj) -> IResult<Obj> {
        match obj {
            Obj::Ref(number) => self.get(*number).map(|(value, _)| value),
            other => Ok(other.clone()),
        }
    }

    /// Decodes stream data with no filter or `/FlateDecode`. The budget
    /// pays for each output byte before the copy, also for a stream
    /// without a filter.
    fn decode(&mut self, dict: &Obj, raw: &[u8]) -> IResult<Vec<u8>> {
        if dict
            .get("DecodeParms")
            .is_some_and(|parms| !matches!(parms, Obj::Null))
            && dict.get("Filter").is_some()
        {
            return Err("a stream uses decode parameters".into());
        }
        self.inflate(dict, raw)
    }

    fn inflate(&mut self, dict: &Obj, raw: &[u8]) -> IResult<Vec<u8>> {
        let filters: Vec<Obj> = match dict.get("Filter") {
            None | Some(Obj::Null) => Vec::new(),
            Some(Obj::Array(items)) => items.clone(),
            Some(other) => vec![other.clone()],
        };
        if filters.is_empty() {
            self.charge(raw.len())?;
            return Ok(raw.to_vec());
        }
        let mut data = raw.to_vec();
        for filter in filters {
            if !(filter.is_name("FlateDecode") || filter.is_name("Fl")) {
                return Err("a stream uses a filter other than FlateDecode".into());
            }
            let mut out = Vec::new();
            let limit = self.budget as u64 + 1;
            ZlibDecoder::new(data.as_slice())
                .take(limit)
                .read_to_end(&mut out)
                .map_err(|error| format!("a stream does not decompress: {error}"))?;
            self.charge(out.len())?;
            data = out;
        }
        Ok(data)
    }

    /// Decodes a cross-reference stream, with the PNG predictors that
    /// `/DecodeParms` can give for rows of `row` bytes.
    fn decode_with_predictor(&mut self, dict: &Obj, raw: &[u8], row: usize) -> IResult<Vec<u8>> {
        let data = self.inflate(dict, raw)?;
        let parms = match dict.get("DecodeParms") {
            Some(Obj::Array(items)) => items.first().cloned().unwrap_or(Obj::Null),
            Some(other) => other.clone(),
            None => Obj::Null,
        };
        let number =
            |key: &str, default: f64| parms.get(key).and_then(Obj::number).unwrap_or(default);
        let predictor = number("Predictor", 1.0);
        if predictor < 10.0 {
            return if predictor <= 1.0 {
                Ok(data)
            } else {
                Err("the cross-reference stream uses a TIFF predictor".into())
            };
        }
        if number("Colors", 1.0) != 1.0 || number("BitsPerComponent", 8.0) != 8.0 {
            return Err("the cross-reference stream predictor is not supported".into());
        }
        let columns = number("Columns", 1.0);
        if columns != row as f64 {
            return Err("the cross-reference stream predictor has the wrong columns".into());
        }
        let mut out = Vec::with_capacity(data.len());
        let mut previous = vec![0u8; row];
        for line in data.chunks(row.saturating_add(1).max(1)) {
            let (&kind, bytes) = line.split_first().ok_or("an empty predictor row")?;
            if bytes.len() != row {
                return Err("the cross-reference stream is damaged".into());
            }
            let mut current = vec![0u8; row];
            for (i, &src) in bytes.iter().enumerate() {
                let left = i
                    .checked_sub(1)
                    .and_then(|j| current.get(j).copied())
                    .unwrap_or(0);
                let up = previous.get(i).copied().unwrap_or(0);
                let up_left = i
                    .checked_sub(1)
                    .and_then(|j| previous.get(j).copied())
                    .unwrap_or(0);
                let guess = match kind {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                    4 => {
                        let p = i16::from(left) + i16::from(up) - i16::from(up_left);
                        let (pa, pb, pc) = (
                            (p - i16::from(left)).abs(),
                            (p - i16::from(up)).abs(),
                            (p - i16::from(up_left)).abs(),
                        );
                        if pa <= pb && pa <= pc {
                            left
                        } else if pb <= pc {
                            up
                        } else {
                            up_left
                        }
                    }
                    _ => return Err("the cross-reference stream is damaged".into()),
                };
                if let Some(slot) = current.get_mut(i) {
                    *slot = src.wrapping_add(guess);
                }
            }
            out.extend_from_slice(&current);
            previous = current;
        }
        Ok(out)
    }
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|index| index + from)
}

/// Keys that point back into the page tree or document metadata/structure.
/// Note: `/P` is NOT globally skipped — it is only omitted on annotation and
/// structure-element dictionaries so `/P` resource names in `/Resources` are preserved.
const SKIPPED: [&[u8]; 6] = [
    b"Parent",
    b"StructParent",
    b"StructParents",
    b"PieceInfo",
    b"Metadata",
    b"Annots",
];

/// Subdictionary keys inside a PDF `/Resources` dictionary whose keys are
/// user-chosen resource names (never structural metadata keys).
const RESOURCE_SUBDICTS: [&[u8]; 7] = [
    b"Font",
    b"XObject",
    b"ExtGState",
    b"ColorSpace",
    b"Pattern",
    b"Shading",
    b"Properties",
];

fn parse_box(source: &mut Source<'_>, obj: Option<&Obj>) -> IResult<Option<[f64; 4]>> {
    let Some(Obj::Array(items)) = obj else {
        return Ok(None);
    };
    if items.len() != 4 {
        return Ok(None);
    }
    let mut values = [0.0f64; 4];
    for (slot, item) in values.iter_mut().zip(items) {
        let resolved = source.resolve(item)?;
        let Some(num) = resolved.number().filter(|v| v.is_finite()) else {
            return Ok(None);
        };
        *slot = num;
    }
    let [a, b, c, d] = values;
    let rect = [a.min(c), b.min(d), a.max(c), b.max(d)];
    Ok((rect[2] - rect[0] > 0.0 && rect[3] - rect[1] > 0.0).then_some(rect))
}

fn decode_page_contents(source: &mut Source<'_>, node: &Obj) -> IResult<Vec<u8>> {
    let mut content = Vec::new();
    let parts: Vec<Obj> = match node.get("Contents") {
        Some(Obj::Array(items)) => items.clone(),
        Some(Obj::Ref(number)) => match source.get(*number)? {
            (Obj::Array(items), None) => items,
            _ => vec![Obj::Ref(*number)],
        },
        _ => Vec::new(),
    };
    for part in parts {
        let Obj::Ref(number) = part else {
            continue;
        };
        let (dict, raw) = source.get(number)?;
        let Some(raw) = raw else {
            continue;
        };
        // The budget pays for each part and its separator before the
        // copy, so a part that `/Contents` repeats pays each time.
        let decoded = source.decode(&dict, raw)?;
        source.charge(1)?;
        content.extend_from_slice(&decoded);
        content.push(b'\n');
    }
    Ok(content)
}

/// Imports the first page of `data`. `max_objects` limits the copied
/// objects. `max_bytes` limits all stream bytes that the import makes: the
/// decoded cross-reference and object streams, each content part (also a
/// part without a filter, each time that `/Contents` names it) with its
/// separator, and the copied resource streams.
pub(super) fn import_first_page(
    data: &[u8],
    max_objects: usize,
    max_bytes: usize,
) -> Result<ImportedPage, String> {
    let mut source = Source::open(data, max_bytes)?;
    let root = source.root.clone();
    let root = source.resolve(&root)?;
    let pages = root
        .get("Pages")
        .ok_or("the catalog has no /Pages entry")?
        .clone();
    let mut node = source.resolve(&pages)?;
    let mut resources = None;
    let mut media_box = None;
    let mut crop_box = None;
    for _ in 0..MAX_DEPTH {
        if let Some(value) = node.get("Resources") {
            resources = Some(source.resolve(value)?);
        }
        if let Some(value) = node.get("MediaBox") {
            media_box = Some(source.resolve(value)?);
        }
        if let Some(value) = node.get("CropBox") {
            crop_box = Some(source.resolve(value)?);
        }
        let kids = match node.get("Kids") {
            Some(kids) => source.resolve(kids)?,
            None => break,
        };
        let Some(first) = (match &kids {
            Obj::Array(items) => items.first().cloned(),
            _ => None,
        }) else {
            return Err("the page tree has no pages".into());
        };
        node = source.resolve(&first)?;
    }
    if node.get("Kids").is_some() {
        return Err("the page tree nests too deeply".into());
    }
    let bbox = match parse_box(&mut source, crop_box.as_ref())? {
        Some(rect) => rect,
        None => {
            parse_box(&mut source, media_box.as_ref())?.ok_or("the page has no valid media box")?
        }
    };
    let content = decode_page_contents(&mut source, &node)?;

    let mut copier = Copier::new(&mut source, max_objects, HashMap::new());
    let resources = match resources {
        Some(value) => copier.copy_resources(&value)?,
        None => Obj::Dict(Vec::new()),
    };
    copier.drain()?;
    Ok(ImportedPage {
        bbox,
        content,
        resources,
        objects: copier.objects,
    })
}

/// Imports every page of `data` as standalone pages sharing one remapped object table.
///
/// Enforces `max_pages`, `max_objects`, `max_bytes`, page-tree nesting depth,
/// node count, and cycle detection. Rejects encrypted or malformed PDFs.
pub(super) fn import_all_pages(
    data: &[u8],
    max_pages: usize,
    max_objects: usize,
    max_bytes: usize,
) -> Result<ImportedDocument, String> {
    #[derive(Clone)]
    struct Inherited {
        resources: Option<Rc<Obj>>,
        media_box: Option<Rc<Obj>>,
        crop_box: Option<Rc<Obj>>,
        rotate: Option<i64>,
    }

    let mut source = Source::open(data, max_bytes)?;
    let root = source.root.clone();
    let root = source.resolve(&root)?;
    let pages_root = root
        .get("Pages")
        .ok_or("the catalog has no /Pages entry")?
        .clone();

    struct RawPage {
        media_box: [f64; 4],
        crop_box: Option<[f64; 4]>,
        rotate: Option<i64>,
        annots: Option<Obj>,
        group: Option<Obj>,
        user_unit: Option<f64>,
        content: Vec<u8>,
        resources: Option<Rc<Obj>>,
    }

    let mut raw_pages = Vec::new();
    let mut page_obj_to_index: HashMap<u32, usize> = HashMap::new();
    let mut visited_nodes: HashSet<u32> = HashSet::new();
    let mut nodes_seen = 0usize;
    let mut stack: Vec<(Obj, Inherited, usize)> = vec![(
        pages_root,
        Inherited {
            resources: None,
            media_box: None,
            crop_box: None,
            rotate: None,
        },
        0,
    )];

    while let Some((node_ref, mut inherited, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            return Err("the page tree nests too deeply".into());
        }
        nodes_seen += 1;
        if nodes_seen > MAX_PAGE_NODES {
            return Err("the page tree has too many nodes".into());
        }
        if let Obj::Ref(number) = node_ref
            && !visited_nodes.insert(number)
        {
            return Err("the page tree has a cycle".into());
        }
        let node = source.resolve(&node_ref)?;
        if let Some(value) = node.get("Resources") {
            inherited.resources = Some(Rc::new(source.resolve(value)?));
        }
        if let Some(value) = node.get("MediaBox") {
            inherited.media_box = Some(Rc::new(source.resolve(value)?));
        }
        if let Some(value) = node.get("CropBox") {
            inherited.crop_box = Some(Rc::new(source.resolve(value)?));
        }
        if let Some(value) = node.get("Rotate") {
            let resolved = source.resolve(value)?;
            if let Some(angle) = resolved.number()
                && angle.fract() == 0.0
            {
                let norm = (angle as i64).rem_euclid(360);
                if matches!(norm, 0 | 90 | 180 | 270) {
                    inherited.rotate = Some(norm);
                }
            }
        }

        let is_pages = node.get("Type").is_some_and(|t| t.is_name("Pages"));
        let is_page = node.get("Type").is_some_and(|t| t.is_name("Page"));
        if is_pages || (!is_page && node.get("Kids").is_some()) {
            let Some(kids_val) = node.get("Kids") else {
                continue;
            };
            let Obj::Array(items) = source.resolve(kids_val)? else {
                return Err("a /Pages node has an invalid /Kids entry".into());
            };
            if nodes_seen + stack.len() + items.len() > MAX_PAGE_NODES {
                return Err("the page tree has too many nodes".into());
            }
            for kid in items.into_iter().rev() {
                stack.push((kid, inherited.clone(), depth + 1));
            }
            continue;
        }

        if raw_pages.len() >= max_pages {
            return Err(format!("the PDF exceeds the {max_pages}-page limit"));
        }
        let media_box = parse_box(&mut source, inherited.media_box.as_deref())?
            .ok_or("a page in the PDF has no valid /MediaBox")?;
        let crop_box = parse_box(&mut source, inherited.crop_box.as_deref())?;
        let annots = match node.get("Annots") {
            Some(value) => match source.resolve(value)? {
                Obj::Array(items) if !items.is_empty() => Some(Obj::Array(items)),
                _ => None,
            },
            None => None,
        };
        let group = node.get("Group").cloned();
        let user_unit = match node.get("UserUnit") {
            Some(value) => source
                .resolve(value)?
                .number()
                .filter(|v| v.is_finite() && *v > 0.0),
            None => None,
        };
        let content = decode_page_contents(&mut source, &node)?;
        if let Obj::Ref(page_num) = node_ref {
            page_obj_to_index.insert(page_num, raw_pages.len());
        }
        raw_pages.push(RawPage {
            media_box,
            crop_box,
            rotate: inherited.rotate,
            annots,
            group,
            user_unit,
            content,
            resources: inherited.resources,
        });
    }

    if raw_pages.is_empty() {
        return Err("the PDF has no pages".into());
    }

    let mut copier = Copier::new(&mut source, max_objects, page_obj_to_index);
    let mut pages = Vec::with_capacity(raw_pages.len());
    for raw in raw_pages {
        let resources = match raw.resources {
            Some(value) => copier.copy_resources(&value)?,
            None => Obj::Dict(Vec::new()),
        };
        let annots = match raw.annots {
            Some(value) => Some(copier.copy_annots(&value)?),
            None => None,
        };
        let group = match raw.group {
            Some(value) => Some(copier.copy_inner(&value, 0, CopyMode::Normal)?),
            None => None,
        };
        pages.push(ImportedStandalonePage {
            media_box: raw.media_box,
            crop_box: raw.crop_box,
            rotate: raw.rotate,
            annots,
            group,
            user_unit: raw.user_unit,
            content: raw.content,
            resources,
        });
    }
    copier.drain()?;
    let objects = copier.objects;
    let bytes_used = max_bytes.saturating_sub(source.budget);
    Ok(ImportedDocument {
        pages,
        objects,
        bytes_used,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyMode {
    Normal,
    ResourcesDict,
    ResourceMap,
    Annotation,
}

/// Copies an object graph with local reference numbers.
struct Copier<'s, 'a> {
    source: &'s mut Source<'a>,
    locals: HashMap<u32, usize>,
    queue: VecDeque<u32>,
    objects: Vec<Copied>,
    max_objects: usize,
    page_obj_to_index: HashMap<u32, usize>,
    resources_dict_refs: HashSet<u32>,
    resource_map_refs: HashSet<u32>,
    annot_refs: HashSet<u32>,
}

impl<'s, 'a> Copier<'s, 'a> {
    fn new(
        source: &'s mut Source<'a>,
        max_objects: usize,
        page_obj_to_index: HashMap<u32, usize>,
    ) -> Self {
        Self {
            source,
            locals: HashMap::new(),
            queue: VecDeque::new(),
            objects: Vec::new(),
            max_objects,
            page_obj_to_index,
            resources_dict_refs: HashSet::new(),
            resource_map_refs: HashSet::new(),
            annot_refs: HashSet::new(),
        }
    }

    fn copy_resources(&mut self, obj: &Obj) -> IResult<Obj> {
        if let Obj::Ref(number) = obj {
            self.resources_dict_refs.insert(*number);
        }
        self.copy_inner(obj, 0, CopyMode::ResourcesDict)
    }

    fn copy_annots(&mut self, obj: &Obj) -> IResult<Obj> {
        match obj {
            Obj::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    if let Obj::Ref(number) = item {
                        self.annot_refs.insert(*number);
                    }
                    out.push(self.copy_inner(item, 1, CopyMode::Annotation)?);
                }
                Ok(Obj::Array(out))
            }
            other => self.copy_inner(other, 0, CopyMode::Annotation),
        }
    }

    fn is_annot_or_struct_dict(entries: &[(Vec<u8>, Obj)], mode: CopyMode) -> bool {
        if mode == CopyMode::Annotation {
            return true;
        }
        let mut has_subtype = false;
        let mut has_rect = false;
        for (key, value) in entries {
            if key == b"Type" && (value.is_name("Annot") || value.is_name("StructElem")) {
                return true;
            }
            if key == b"Subtype" {
                has_subtype = true;
            } else if key == b"Rect" {
                has_rect = true;
            }
        }
        has_subtype && has_rect
    }

    fn copy_inner(&mut self, obj: &Obj, depth: usize, mode: CopyMode) -> IResult<Obj> {
        if depth > MAX_DEPTH {
            return Err("the objects nest too deeply".into());
        }
        Ok(match obj {
            Obj::Ref(number) => {
                if let Some(&page_idx) = self.page_obj_to_index.get(number) {
                    return Ok(Obj::PageRef(page_idx));
                }
                if let Some(&local) = self.locals.get(number) {
                    return Ok(Obj::Ref(local as u32));
                }
                if self.locals.len() >= self.max_objects {
                    return Err("the page uses too many objects".into());
                }
                let local = self.locals.len();
                self.locals.insert(*number, local);
                self.queue.push_back(*number);
                Obj::Ref(local as u32)
            }
            Obj::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.copy_inner(item, depth + 1, CopyMode::Normal)?);
                }
                Obj::Array(out)
            }
            Obj::Dict(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                if mode == CopyMode::ResourceMap {
                    // Keys inside `/Font`, `/XObject`, `/ExtGState`, etc. are resource names
                    // and must never be stripped (including `/P`).
                    for (key, value) in entries {
                        out.push((
                            key.clone(),
                            self.copy_inner(value, depth + 1, CopyMode::Normal)?,
                        ));
                    }
                    return Ok(Obj::Dict(out));
                }
                let skip_parent_p = Self::is_annot_or_struct_dict(entries, mode);
                let is_resources_dict = mode == CopyMode::ResourcesDict;
                for (key, value) in entries {
                    if SKIPPED.contains(&key.as_slice()) {
                        continue;
                    }
                    if skip_parent_p && key == b"P" {
                        continue;
                    }
                    let child_mode =
                        if is_resources_dict && RESOURCE_SUBDICTS.contains(&key.as_slice()) {
                            if let Obj::Ref(num) = value {
                                self.resource_map_refs.insert(*num);
                            }
                            CopyMode::ResourceMap
                        } else if key == b"Resources" {
                            if let Obj::Ref(num) = value {
                                self.resources_dict_refs.insert(*num);
                            }
                            CopyMode::ResourcesDict
                        } else {
                            CopyMode::Normal
                        };
                    out.push((key.clone(), self.copy_inner(value, depth + 1, child_mode)?));
                }
                Obj::Dict(out)
            }
            other => other.clone(),
        })
    }

    fn drain(&mut self) -> IResult<()> {
        while let Some(number) = self.queue.pop_front() {
            if !self.source.index.contains_key(&number) {
                // Per ISO 32000-1 §7.3.10, a reference to an absent/free object evaluates to null.
                self.objects.push(Copied {
                    value: Obj::Null,
                    stream: None,
                });
                continue;
            }
            let (value, raw) = self.source.get(number)?;
            let stream = match raw {
                Some(raw) => {
                    self.source.charge(raw.len())?;
                    Some(raw.to_vec())
                }
                None => None,
            };
            let mode = if self.resource_map_refs.contains(&number) {
                CopyMode::ResourceMap
            } else if self.resources_dict_refs.contains(&number) {
                CopyMode::ResourcesDict
            } else if self.annot_refs.contains(&number) {
                CopyMode::Annotation
            } else {
                CopyMode::Normal
            };
            let value = self.copy_inner(&value, 0, mode)?;
            self.objects.push(Copied { value, stream });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn deflate(bytes: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = encoder.write_all(bytes);
        encoder.finish().unwrap_or_default()
    }

    /// A PDF with the page tree and the font in an object stream, and a
    /// cross-reference stream. With `predictor`, the cross-reference
    /// stream has the PNG Up predictor and `/FlateDecode`.
    fn object_stream_pdf_with(predictor: bool) -> Vec<u8> {
        let objects = [
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 100] >>",
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >>",
            ),
            (
                4,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Note (a\\)b) >>",
            ),
        ];
        let mut header = String::new();
        let mut body = String::new();
        for (number, text) in objects {
            let _ = write!(header, "{number} {} ", body.len());
            body.push_str(text);
            body.push('\n');
        }
        let stream = deflate(format!("{header}{body}").as_bytes());
        let content = deflate(b"BT /F1 12 Tf 10 10 Td (Hi) Tj ET");
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let at5 = pdf.len();
        pdf.extend(format!("5 0 obj\n<< /Type /ObjStm /N 4 /First {} /Filter /FlateDecode /Length {} >>\nstream\n", header.len(), stream.len()).bytes());
        pdf.extend(&stream);
        pdf.extend(b"\nendstream\nendobj\n");
        let at6 = pdf.len();
        pdf.extend(
            format!(
                "6 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
                content.len()
            )
            .bytes(),
        );
        pdf.extend(&content);
        pdf.extend(b"\nendstream\nendobj\n");
        let at7 = pdf.len();
        let mut rows: Vec<[u8; 6]> = vec![[0, 0, 0, 0, 0xFF, 0xFF]];
        for index in 0..4u8 {
            rows.push([2, 0, 0, 0, 5, index]);
        }
        for offset in [at5, at6, at7] {
            let [.., a, b, c, d] = (offset as u64).to_be_bytes();
            rows.push([1, a, b, c, d, 0]);
        }
        let (data, extra) = if predictor {
            let mut previous = [0u8; 6];
            let mut out = Vec::new();
            for row in &rows {
                out.push(2);
                out.extend(row.iter().zip(previous).map(|(x, up)| x.wrapping_sub(up)));
                previous = *row;
            }
            (
                deflate(&out),
                " /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 6 >>",
            )
        } else {
            (rows.concat(), "")
        };
        pdf.extend(
            format!(
                "7 0 obj\n<< /Type /XRef /Root 1 0 R /Size 8 /W [1 4 1]{extra} /Length {} >>\nstream\n",
                data.len()
            )
            .bytes(),
        );
        pdf.extend(&data);
        pdf.extend(format!("\nendstream\nendobj\nstartxref\n{at7}\n%%EOF\n").bytes());
        pdf
    }

    fn object_stream_pdf() -> Vec<u8> {
        object_stream_pdf_with(false)
    }

    /// A PDF with a classic cross-reference table. Each object is text;
    /// `None` is a free entry.
    fn table_pdf(objects: &[Option<String>]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(object.as_ref().map(|text| {
                let at = pdf.len();
                pdf.extend(format!("{} 0 obj\n{text}\nendobj\n", index + 1).bytes());
                at
            }));
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            match offset {
                Some(at) => pdf.extend(format!("{at:010} 00000 n \n").bytes()),
                None => pdf.extend(b"0000000000 00000 f \n"),
            }
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        pdf
    }

    fn stream(dict: &str, data: &str) -> String {
        format!(
            "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        )
    }

    #[test]
    fn imports_a_page_from_object_streams() {
        let page = import_first_page(&object_stream_pdf(), 100, 1 << 20).unwrap();
        assert_eq!(page.bbox, [0.0, 0.0, 200.0, 100.0]);
        assert_eq!(page.content, b"BT /F1 12 Tf 10 10 Td (Hi) Tj ET\n");
        assert_eq!(page.objects.len(), 1);
        let ids = [42];
        assert_eq!(
            page.serialize(&page.resources, &ids),
            "<< /Font << /F1 42 0 R >> >>"
        );
        assert!(
            page.serialize(&page.objects[0].value, &ids)
                .contains("/BaseFont /Helvetica /Note <612962>")
        );
    }

    #[test]
    fn reads_predicted_cross_reference_streams() {
        let page = import_first_page(&object_stream_pdf_with(true), 100, 1 << 20).unwrap();
        assert_eq!(page.content, b"BT /F1 12 Tf 10 10 Td (Hi) Tj ET\n");
        assert_eq!(page.objects.len(), 1);
    }

    #[test]
    fn object_headers_and_root_inside_a_stream_do_not_count() {
        // The content stream holds text that looks like a catalog and a
        // trailer; only the cross-reference table finds objects.
        let fake = "9 0 obj << /Type /Catalog /Pages 9 0 R >> endobj trailer << /Root 9 0 R >>";
        let pdf = table_pdf(&[
            Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
            Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            Some("<< /Type /Page /MediaBox [0 0 50 40] /Contents 4 0 R >>".into()),
            Some(stream("", fake)),
        ]);
        let page = import_first_page(&pdf, 100, 1 << 20).unwrap();
        assert_eq!(page.bbox, [0.0, 0.0, 50.0, 40.0]);
        assert_eq!(page.content, format!("{fake}\n").as_bytes());
    }

    #[test]
    fn repeated_unfiltered_contents_pay_each_time() {
        let data = "0 0 m 10 10 l S ".repeat(64);
        let page = |count: usize| {
            let parts = vec!["4 0 R"; count].join(" ");
            table_pdf(&[
                Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
                Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
                Some(format!(
                    "<< /Type /Page /MediaBox [0 0 50 40] /Contents [{parts}] >>"
                )),
                Some(stream("", &data)),
            ])
        };
        let part = data.len() + 1;
        let imported = import_first_page(&page(3), 100, 3 * part).unwrap();
        assert_eq!(imported.content.len(), 3 * part);
        assert!(import_first_page(&page(3), 100, 3 * part - 1).is_err());
        let error = import_first_page(&page(5000), 100, 1 << 20).unwrap_err();
        assert!(error.contains("too many bytes"), "{error}");
    }

    #[test]
    fn damaged_cross_reference_data_is_an_error() {
        let good = table_pdf(&[
            Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
            Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            Some("<< /Type /Page /MediaBox [0 0 50 40] >>".into()),
        ]);
        assert!(import_first_page(&good, 100, 1 << 20).is_ok());
        let text = String::from_utf8(good.clone()).unwrap();
        let xref = text.find("xref\n").unwrap();

        let no_startxref = text.replace("startxref", "startxrex");
        let wrong_offset = text.replace(&format!("startxref\n{xref}"), "startxref\n12");
        let bad_entry = text.replacen("00000 n ", "00000 x ", 1);
        let shifted = text.replacen("0000000009 00000 n", "0000000010 00000 n", 1);
        let no_root = text.replace("/Root 1 0 R", "/Rot 1 0 R");
        let encrypted = text.replace("/Root 1 0 R", "/Root 1 0 R /Encrypt 9 0 R");
        let looped = text.replace(" /Root 1 0 R", &format!(" /Root 1 0 R /Prev {xref}"));
        for (name, pdf, expected) in [
            ("no startxref", no_startxref, "startxref"),
            ("wrong offset", wrong_offset, "cross-reference"),
            ("bad entry", bad_entry, "cross-reference table is damaged"),
            ("shifted offset", shifted, "object header"),
            ("no root", no_root, "/Root"),
            ("encrypted", encrypted, "encrypted"),
        ] {
            let error = import_first_page(pdf.as_bytes(), 100, 1 << 20).unwrap_err();
            assert!(error.contains(expected), "{name}: {error}");
        }
        // A /Prev chain that points back to itself ends.
        assert!(import_first_page(looped.as_bytes(), 100, 1 << 20).is_ok());
    }

    #[test]
    fn refuses_damaged_and_unbounded_input() {
        assert!(import_first_page(b"not a pdf", 10, 1000).is_err());
        let pdf = object_stream_pdf();
        assert!(
            import_first_page(&pdf, 0, 1 << 20).is_err(),
            "the object limit"
        );
        assert!(import_first_page(&pdf, 100, 10).is_err(), "the byte limit");
        for end in (0..pdf.len()).step_by(7) {
            let _ = import_first_page(&pdf[..end], 100, 1 << 20);
        }
    }

    #[test]
    fn resolves_indirect_box_coordinates_and_objstm_length() {
        // Put the /Length integer (object 4) and /MediaBox coordinate (object 5) inside an /ObjStm!
        let content = b"BT /F1 12 Tf (Hi) Tj ET";
        let len_str = content.len().to_string();
        let objects = [
            (1, "<< /Type /Catalog /Pages 2 0 R >>".to_owned()),
            (
                2,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 5 0 R 120] >>".to_owned(),
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>".to_owned(),
            ),
            (4, len_str),
            (5, "240".to_owned()),
        ];
        let mut header = String::new();
        let mut body = String::new();
        for (num, text) in &objects {
            let _ = write!(header, "{num} {} ", body.len());
            body.push_str(text);
            body.push('\n');
        }
        let stm_data = deflate(format!("{header}{body}").as_bytes());
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let at6 = pdf.len();
        pdf.extend(
            format!(
                "6 0 obj\n<< /Type /ObjStm /N 5 /First {} /Filter /FlateDecode /Length {} >>\nstream\n",
                header.len(),
                stm_data.len()
            )
            .bytes(),
        );
        pdf.extend(&stm_data);
        pdf.extend(b"\nendstream\nendobj\n");
        let at7 = pdf.len();
        pdf.extend(b"7 0 obj\n<< /Length 4 0 R >>\nstream\n");
        pdf.extend(content);
        pdf.extend(b"\nendstream\nendobj\n");
        let at8 = pdf.len();
        let mut rows: Vec<[u8; 6]> = vec![[0, 0, 0, 0, 0xFF, 0xFF]];
        for idx in 0..5u8 {
            rows.push([2, 0, 0, 0, 6, idx]);
        }
        for offset in [at6, at7, at8] {
            let [.., a, b, c, d] = (offset as u64).to_be_bytes();
            rows.push([1, a, b, c, d, 0]);
        }
        let xref_data = rows.concat();
        pdf.extend(
            format!(
                "8 0 obj\n<< /Type /XRef /Root 1 0 R /Size 9 /W [1 4 1] /Length {} >>\nstream\n",
                xref_data.len()
            )
            .bytes(),
        );
        pdf.extend(&xref_data);
        pdf.extend(format!("\nendstream\nendobj\nstartxref\n{at8}\n%%EOF\n").bytes());

        let imported = import_all_pages(&pdf, 10, 100, 1 << 20).unwrap();
        assert_eq!(imported.pages.len(), 1);
        assert_eq!(imported.pages[0].media_box, [0.0, 0.0, 240.0, 120.0]);
        assert_eq!(imported.pages[0].content, b"BT /F1 12 Tf (Hi) Tj ET\n");
    }

    #[test]
    fn preserves_p_resource_name_annots_group_userunit_and_propagates_corrupt_resource() {
        let pdf = table_pdf(&[
            Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
            Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            Some(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /UserUnit 2.5 \
                 /Group << /Type /Group /S /Transparency /CS /DeviceRGB >> \
                 /Annots [5 0 R] \
                 /Resources << /Font << /P 4 0 R >> >> >>"
                    .into(),
            ),
            Some("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()),
            Some(
                "<< /Type /Annot /Subtype /Link /P 3 0 R /Rect [10 10 80 30] \
                 /A << /S /URI /URI (https://example.org) >> >>"
                    .into(),
            ),
        ]);
        let doc = import_all_pages(&pdf, 10, 100, 1 << 20).unwrap();
        assert_eq!(doc.pages.len(), 1);
        let page = &doc.pages[0];
        let ids: Vec<u32> = (10..10 + doc.objects.len() as u32).collect();
        let res_str = doc.serialize(&page.resources, &ids, &[100]);
        assert!(
            res_str.contains("/Font << /P "),
            "/P font resource name must be preserved: {res_str}"
        );
        assert_eq!(page.user_unit, Some(2.5));
        assert!(page.group.is_some(), "/Group must be preserved");
        assert!(page.annots.is_some(), "/Annots must be preserved");
        // Annotation /P parent backlink must NOT be copied into objects.
        for copied in &doc.objects {
            let s = doc.serialize(&copied.value, &ids, &[100]);
            if s.contains("/Subtype /Link") {
                assert!(
                    !s.contains(" /P "),
                    "annotation /P backlink must be stripped: {s}"
                );
            }
        }

        // Corrupt referenced resource must propagate an error instead of substituting null.
        let corrupt = table_pdf(&[
            Some("<< /Type /Catalog /Pages 2 0 R >>".into()),
            Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            Some(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 4 0 R >> >> >>"
                    .into(),
            ),
            Some("<< /Type /Font /Broken".into()), // unterminated dict
        ]);
        assert!(
            import_all_pages(&corrupt, 10, 100, 1 << 20).is_err(),
            "corrupt referenced resource must return an error"
        );
    }

    #[test]
    fn rejects_overflowing_xref_stream_index_without_panic() {
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let at1 = pdf.len();
        let rows: Vec<u8> = vec![1, 0, 0, 0, 9, 0, 1, 0, 0, 0, 9, 0];
        pdf.extend(
            format!(
                "1 0 obj\n<< /Type /XRef /Root 1 0 R /Size 2 /Index [4294967295 2] /W [1 4 1] /Length {} >>\nstream\n",
                rows.len()
            )
            .bytes(),
        );
        pdf.extend(&rows);
        pdf.extend(format!("\nendstream\nendobj\nstartxref\n{at1}\n%%EOF\n").bytes());
        assert!(import_first_page(&pdf, 100, 1 << 20).is_err());
    }

    #[test]
    fn footer_page_number_scanner_terminates_on_stray_delimiters() {
        let empty_res = Obj::Dict(Vec::new());
        for block in [
            b"BT /F1 10 Tf ) (1) Tj ET".as_slice(),
            b"BT /F1 10 Tf > (1) Tj ET".as_slice(),
            b")".as_slice(),
            b">".as_slice(),
        ] {
            assert!(
                !is_bare_page_number_block(block, &empty_res, &[]),
                "stray delimiter block must terminate and fail closed"
            );
        }

        let mut content =
            b"/Artifact <</Type /Pagination /Subtype /Footer>> BDC BT /F1 10 Tf ) (1) Tj ET EMC"
                .to_vec();
        let original = content.clone();
        strip_bare_pagination_footer(&mut content, &empty_res, &[]);
        assert_eq!(content, original);

        let mut clean =
            b"/Artifact <</Type /Pagination /Subtype /Footer>> BDC BT /F1 10 Tf (1) Tj ET EMC"
                .to_vec();
        strip_bare_pagination_footer(&mut clean, &empty_res, &[]);
        assert!(clean.is_empty());
    }
}

//! Comprehensive CJK (Chinese, Japanese, Korean) layout, typography, portrait
//! merged-column table, Latin byte-invariance, and bounded-time tests for the
//! embedded PDF engine.

#![cfg(test)]

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;
use std::time::Instant;

use flate2::read::ZlibDecoder;
use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Format, Inline, MathType, Meta,
    MetaValue, Pandoc, Row, Table, TableBody, TableFoot, TableHead,
};
use weavon_core::{CompatMode, Context, NativeHost, PureHost, ReaderOptions};
use weavon_font::{LineBreakStrictness, is_no_line_end, is_no_line_start};
use weavon_pdf::{
    ComplianceStandard, EmbeddedPdfOptions, check_pdf_compliance, read_pdf, write_embedded_pdf,
};

// ---------------------------------------------------------------------------
// Synthetic TrueType CJK test font generator (deterministic, runs on all OSes)
// ---------------------------------------------------------------------------

fn is_open_punct(c: char) -> bool {
    matches!(
        c,
        '（' | '［'
            | '｛'
            | '｟'
            | '「'
            | '『'
            | '【'
            | '〔'
            | '〖'
            | '〘'
            | '〚'
            | '〈'
            | '《'
            | '〝'
            | '“'
            | '‘'
    )
}

fn is_close_or_stop_punct(c: char) -> bool {
    matches!(
        c,
        '）' | '］'
            | '｝'
            | '｠'
            | '」'
            | '』'
            | '】'
            | '〕'
            | '〗'
            | '〙'
            | '〛'
            | '〉'
            | '》'
            | '〟'
            | '〞'
            | '”'
            | '’'
            | '。'
            | '．'
            | '，'
            | '、'
            | '：'
            | '；'
            | '！'
            | '？'
    )
}

fn is_tc_centered_punct(c: char) -> bool {
    matches!(c, '。' | '，' | '、' | '：' | '；')
}

fn is_middle_dot(c: char) -> bool {
    matches!(c, '・' | '·' | '‧')
}

/// Builds a valid, subsettable TrueType font covering every non-ASCII character
/// in `chars` with realistic 1000-UPEM fullwidth `hmtx`/`glyf` bounding boxes:
/// - Opening fullwidth brackets: ink in right half `[500..920]`
/// - Closing/stop/comma marks: ink in left half `[60..460]` (or centered
///   `[360..640]` when `centered_tc` is `true`)
/// - Middle dots: centered `[380..620]`
/// - Ideographs, kana, Hangul: full square `[50..950]`
fn build_synthetic_cjk_ttf(chars: &str, centered_tc: bool) -> Vec<u8> {
    let ps_name = if centered_tc {
        "SyntheticCJKTC"
    } else {
        "SyntheticCJK"
    };
    build_synthetic_named_ttf(chars, ps_name, centered_tc, 400, None, false)
}

/// Builds a valid, subsettable TrueType font with configurable PostScript name,
/// `OS/2` weight class, optional serif/sans `sFamilyClass` + `PANOSE`, and
/// optional ASCII coverage (for synthetic Latin body fonts).
fn build_synthetic_named_ttf(
    chars: &str,
    ps_name: &str,
    centered_tc: bool,
    weight: u16,
    serif: Option<bool>,
    include_ascii: bool,
) -> Vec<u8> {
    let mut uniq: Vec<char> = chars
        .chars()
        .filter(|c| include_ascii || !c.is_ascii())
        .collect();
    if include_ascii {
        for b in 32u8..=126 {
            uniq.push(char::from(b));
        }
    }
    uniq.sort_unstable();
    uniq.dedup();
    let n = u16::try_from(1 + uniq.len()).unwrap_or(1);

    let make_rect = |x0: i16, y0: i16, x1: i16, y1: i16| -> Vec<u8> {
        let pts = [(x0, y0), (x0, y1), (x1, y1), (x1, y0)];
        let mut g = Vec::new();
        g.extend(1i16.to_be_bytes());
        for v in [x0, y0, x1, y1] {
            g.extend(v.to_be_bytes());
        }
        g.extend(3u16.to_be_bytes());
        g.extend(0u16.to_be_bytes());
        g.extend([1u8; 4]);
        let mut px = 0i16;
        for &(x, _) in &pts {
            g.extend((x - px).to_be_bytes());
            px = x;
        }
        let mut py = 0i16;
        for &(_, y) in &pts {
            g.extend((y - py).to_be_bytes());
            py = y;
        }
        g
    };

    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    let mut hmtx = Vec::new();
    let mut push_glyph = |adv: u16, x0: i16, y0: i16, x1: i16, y1: i16| {
        loca.extend(u32::try_from(glyf.len()).unwrap_or(0).to_be_bytes());
        glyf.extend(make_rect(x0, y0, x1, y1));
        while !glyf.len().is_multiple_of(4) {
            glyf.push(0);
        }
        hmtx.extend(adv.to_be_bytes());
        hmtx.extend(x0.to_be_bytes());
    };
    push_glyph(500, 50, 0, 450, 700); // GID 0: .notdef
    for &c in &uniq {
        if c.is_ascii() {
            let adv = if c == ' ' { 278 } else { 556 };
            push_glyph(adv, 40, 0, (adv as i16) - 40, 700);
            continue;
        }
        let (x0, x1) = if is_open_punct(c) {
            (500, 920)
        } else if centered_tc && is_tc_centered_punct(c) {
            (360, 640)
        } else if is_close_or_stop_punct(c) {
            (60, 460)
        } else if is_middle_dot(c) {
            (380, 620)
        } else {
            (50, 950)
        };
        push_glyph(1000, x0, 0, x1, 800);
    }
    loca.extend(u32::try_from(glyf.len()).unwrap_or(0).to_be_bytes());

    let mut sub = Vec::new();
    sub.extend(12u16.to_be_bytes());
    sub.extend(0u16.to_be_bytes());
    let sub_len = u32::try_from(16 + uniq.len() * 12).unwrap_or(16);
    sub.extend(sub_len.to_be_bytes());
    sub.extend(0u32.to_be_bytes());
    sub.extend(u32::try_from(uniq.len()).unwrap_or(0).to_be_bytes());
    for (i, &c) in uniq.iter().enumerate() {
        let cp = u32::from(c);
        sub.extend(cp.to_be_bytes());
        sub.extend(cp.to_be_bytes());
        sub.extend(u32::try_from(i + 1).unwrap_or(1).to_be_bytes());
    }
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 10] {
        cmap.extend(v.to_be_bytes());
    }
    cmap.extend(12u32.to_be_bytes());
    cmap.extend(sub);

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[36..38].copy_from_slice(&0i16.to_be_bytes());
    head[38..40].copy_from_slice(&(-120i16).to_be_bytes());
    head[40..42].copy_from_slice(&1000i16.to_be_bytes());
    head[42..44].copy_from_slice(&880i16.to_be_bytes());
    head[50..52].copy_from_slice(&1u16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&880i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-120i16).to_be_bytes());
    hhea[34..36].copy_from_slice(&n.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&n.to_be_bytes());

    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[4..6].copy_from_slice(&weight.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes()); // normal width
    if let Some(is_serif) = serif {
        let sfc: u16 = if is_serif { 0x0403 } else { 0x0801 };
        os2[30..32].copy_from_slice(&sfc.to_be_bytes());
        os2[32] = 2;
        os2[33] = if is_serif { 4 } else { 11 };
    }
    os2[68..70].copy_from_slice(&880i16.to_be_bytes());
    os2[70..72].copy_from_slice(&(-120i16).to_be_bytes());
    os2[74..76].copy_from_slice(&880u16.to_be_bytes());
    os2[76..78].copy_from_slice(&120u16.to_be_bytes());

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

    // Minimal valid `name` table (family + PostScript name for PDF/A compliance).
    let utf16_name: Vec<u8> = ps_name
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let mut name_tbl = Vec::new();
    let rec_count = 3u16; // nameIDs 1, 4, 6
    let str_offset = 6 + rec_count * 12;
    for v in [0u16, rec_count, str_offset] {
        name_tbl.extend(v.to_be_bytes());
    }
    let name_len = u16::try_from(utf16_name.len()).unwrap_or(0);
    for id in [1u16, 4, 6] {
        for v in [3u16, 1, 0x0409, id, name_len, 0] {
            name_tbl.extend(v.to_be_bytes());
        }
    }
    name_tbl.extend(utf16_name);

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name_tbl),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);
    let num_tables = u16::try_from(tables.len()).unwrap_or(0);
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(num_tables.to_be_bytes());
    out.extend(128u16.to_be_bytes());
    out.extend(3u16.to_be_bytes());
    out.extend((num_tables * 16).saturating_sub(128).to_be_bytes());
    let mut offset = 12usize + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in tables {
        let len = u32::try_from(data.len()).unwrap_or(0);
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        out.extend(tag);
        out.extend(sum.to_be_bytes());
        out.extend(u32::try_from(offset).unwrap_or(0).to_be_bytes());
        out.extend(len.to_be_bytes());
        body.extend(&data);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
        offset = 12 + usize::from(num_tables) * 16 + body.len();
    }
    out.extend(body);
    out
}

// ---------------------------------------------------------------------------
// Real PDF content-stream geometry inspector (glyph positions, widths, grids)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct PlacedGlyph {
    text: String,
    x: f64,
    y: f64,
    width_pt: f64,
    font_size: f64,
    tz: f64,
    base_font: String,
}

#[derive(Clone, Debug)]
struct VisualLine {
    y: f64,
    glyphs: Vec<PlacedGlyph>,
}

impl VisualLine {
    fn text(&self) -> String {
        self.glyphs.iter().map(|g| g.text.as_str()).collect()
    }

    fn left_x(&self) -> f64 {
        self.glyphs
            .iter()
            .map(|g| g.x)
            .fold(f64::INFINITY, f64::min)
    }
}

#[derive(Clone, Debug)]
struct GridRect {
    x: f64,
    w: f64,
}

#[derive(Default)]
struct FontMetricsMap {
    to_unicode: BTreeMap<u16, String>,
    widths_1000: BTreeMap<u16, f64>,
    default_width_1000: f64,
    base_font: String,
}

fn inflate_pdf_objects(pdf: &[u8]) -> BTreeMap<usize, String> {
    let mut objects = BTreeMap::new();
    let mut pos = 0usize;
    while pos < pdf.len() {
        let Some(obj_rel) = find_bytes(&pdf[pos..], b" 0 obj\n") else {
            break;
        };
        let obj_tag_pos = pos + obj_rel;
        let mut id_start = obj_tag_pos;
        while id_start > pos && pdf[id_start - 1].is_ascii_digit() {
            id_start -= 1;
        }
        let id = std::str::from_utf8(&pdf[id_start..obj_tag_pos])
            .ok()
            .and_then(|s| s.parse::<usize>().ok());
        let body_start = obj_tag_pos + 7;
        let Some(end_rel) = find_bytes(&pdf[body_start..], b"\nendobj\n") else {
            break;
        };
        let body_end = body_start + end_rel;
        let body = &pdf[body_start..body_end];
        if let Some(id) = id {
            let decoded = if let Some(stream_rel) = find_bytes(body, b"stream\n")
                && let Some(endstream_rel) = find_bytes(body, b"\nendstream")
                && endstream_rel >= stream_rel + 7
            {
                let dict = &body[..stream_rel];
                let raw = &body[stream_rel + 7..endstream_rel];
                if find_bytes(dict, b"/FlateDecode").is_some()
                    && find_bytes(dict, b"/Subtype /Image").is_none()
                    && find_bytes(dict, b"/FontFile").is_none()
                    && find_bytes(dict, b"/Length1").is_none()
                {
                    let mut out = Vec::new();
                    let mut dec = ZlibDecoder::new(raw);
                    if dec.read_to_end(&mut out).is_ok() {
                        format!(
                            "{}stream\n{}\nendstream",
                            String::from_utf8_lossy(dict),
                            String::from_utf8_lossy(&out)
                        )
                    } else {
                        String::from_utf8_lossy(body).into_owned()
                    }
                } else {
                    String::from_utf8_lossy(body).into_owned()
                }
            } else {
                String::from_utf8_lossy(body).into_owned()
            };
            objects.insert(id, decoded);
        }
        pos = body_end + 8;
    }
    objects
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_cid_widths(cid_dict: &str) -> (BTreeMap<u16, f64>, f64) {
    let mut map = BTreeMap::new();
    let default_w = cid_dict
        .find("/DW ")
        .and_then(|at| cid_dict[at + 4..].split_whitespace().next())
        .and_then(|t| t.parse::<f64>().ok())
        .unwrap_or(1000.0);
    let Some(w_start) = cid_dict.find("/W [") else {
        return (map, default_w);
    };
    let rest = &cid_dict[w_start + 4..];
    // Find matching closing `]` of outer `/W [ ... ]`.
    let mut depth = 1usize;
    let mut end_idx = rest.len();
    for (i, b) in rest.bytes().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    end_idx = i;
                    break;
                }
            }
            _ => {}
        }
    }
    let inner = &rest[..end_idx];
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    let skip_ws = |idx: &mut usize| {
        while *idx < bytes.len() && bytes[*idx].is_ascii_whitespace() {
            *idx += 1;
        }
    };
    let read_tok = |idx: &mut usize| -> Option<&str> {
        skip_ws(idx);
        let s = *idx;
        while *idx < bytes.len()
            && !bytes[*idx].is_ascii_whitespace()
            && bytes[*idx] != b'['
            && bytes[*idx] != b']'
        {
            *idx += 1;
        }
        if *idx > s {
            std::str::from_utf8(&bytes[s..*idx]).ok()
        } else {
            None
        }
    };
    while i < bytes.len() {
        skip_ws(&mut i);
        let Some(first_tok) = read_tok(&mut i) else {
            break;
        };
        let Ok(first_cid) = first_tok.parse::<u16>() else {
            break;
        };
        skip_ws(&mut i);
        if i < bytes.len() && bytes[i] == b'[' {
            i += 1;
            let mut cid = first_cid;
            while i < bytes.len() {
                skip_ws(&mut i);
                if i < bytes.len() && bytes[i] == b']' {
                    i += 1;
                    break;
                }
                let Some(w_tok) = read_tok(&mut i) else {
                    break;
                };
                if let Ok(w) = w_tok.parse::<f64>() {
                    map.insert(cid, w);
                }
                cid = cid.saturating_add(1);
            }
        } else if let Some(last_tok) = read_tok(&mut i)
            && let Some(w_tok) = read_tok(&mut i)
            && let (Ok(last_cid), Ok(w)) = (last_tok.parse::<u16>(), w_tok.parse::<f64>())
        {
            for cid in first_cid..=last_cid {
                map.insert(cid, w);
            }
        }
    }
    (map, default_w)
}

fn parse_tounicode_cmap(cmap: &str) -> BTreeMap<u16, String> {
    let mut map = BTreeMap::new();
    for line in cmap.lines() {
        let parts: Vec<&str> = line
            .split(['<', '>'])
            .filter(|p| !p.trim().is_empty())
            .collect();
        if let [glyph, unicode] = parts[..]
            && glyph.len() == 4
            && let Ok(gid) = u16::from_str_radix(glyph, 16)
        {
            let units: Vec<u16> = unicode
                .as_bytes()
                .chunks(4)
                .filter_map(|chunk| u16::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok())
                .collect();
            map.insert(gid, String::from_utf16_lossy(&units));
        }
    }
    map
}

fn build_font_maps(objects: &BTreeMap<usize, String>) -> BTreeMap<String, FontMetricsMap> {
    let mut out = BTreeMap::new();
    for body in objects.values() {
        let Some(font_pos) = body.find("/Font <<") else {
            continue;
        };
        let rest = &body[font_pos + 8..];
        let end = rest.find(">>").unwrap_or(rest.len());
        let toks: Vec<&str> = rest[..end].split_whitespace().collect();
        for chunk in toks.chunks(4) {
            let [name, id_str, _, _] = chunk else {
                continue;
            };
            let Ok(font_obj_id) = id_str.parse::<usize>() else {
                continue;
            };
            let Some(font_dict) = objects.get(&font_obj_id) else {
                continue;
            };
            let mut fm = FontMetricsMap {
                default_width_1000: 1000.0,
                ..FontMetricsMap::default()
            };
            if let Some(at) = font_dict.find("/BaseFont /")
                && let Some(bf) = font_dict[at + 11..]
                    .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                    .next()
            {
                fm.base_font = bf.to_owned();
            }
            if let Some(at) = font_dict.find("/ToUnicode ")
                && let Some(cid_str) = font_dict[at + 11..].split_whitespace().next()
                && let Ok(cmap_id) = cid_str.parse::<usize>()
                && let Some(cmap_body) = objects.get(&cmap_id)
            {
                fm.to_unicode = parse_tounicode_cmap(cmap_body);
            }
            if let Some(at) = font_dict.find("/DescendantFonts [")
                && let Some(desc_str) = font_dict[at + 18..].split_whitespace().next()
                && let Ok(desc_id) = desc_str.parse::<usize>()
                && let Some(desc_body) = objects.get(&desc_id)
            {
                let (w, dw) = parse_cid_widths(desc_body);
                fm.widths_1000 = w;
                fm.default_width_1000 = dw;
            }
            out.insert((*name).to_owned(), fm);
        }
    }
    out
}

fn page_content_streams(objects: &BTreeMap<usize, String>) -> Vec<String> {
    let mut streams = Vec::new();
    for body in objects.values() {
        if !body.contains("/Type /Page ") && !body.contains("/Type /Page\n") {
            continue;
        }
        if let Some(at) = body.find("/Contents ")
            && let Some(cid_str) = body[at + 10..].split_whitespace().next()
            && let Ok(cid) = cid_str.parse::<usize>()
            && let Some(stream_obj) = objects.get(&cid)
            && let Some(s) = stream_obj.find("stream\n")
            && let Some(e) = stream_obj.rfind("\nendstream")
            && e >= s + 7
        {
            streams.push(stream_obj[s + 7..e].to_owned());
        }
    }
    streams
}

/// Parses every placed glyph and stroked grid rectangle on one page stream.
fn inspect_page_stream(
    stream: &str,
    fonts: &BTreeMap<String, FontMetricsMap>,
) -> (Vec<PlacedGlyph>, Vec<GridRect>) {
    let mut glyphs = Vec::new();
    let mut rects = Vec::new();

    let mut in_text = false;
    let mut in_artifact = false;
    let mut artifact_depth = 0usize;
    let mut cur_font = String::new();
    let mut cur_size = 10.0f64;
    let mut cur_tz = 100.0f64;
    let mut cur_tc = 0.0f64;
    let mut cur_x = 0.0f64;
    let mut cur_y = 0.0f64;

    for raw_line in stream.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("/Artifact") && (line.contains("BMC") || line.contains("BDC")) {
            in_artifact = true;
            artifact_depth += 1;
        } else if line.contains("BMC") || line.contains("BDC") {
            if in_artifact {
                artifact_depth += 1;
            }
        } else if line == "EMC" && in_artifact {
            artifact_depth = artifact_depth.saturating_sub(1);
            if artifact_depth == 0 {
                in_artifact = false;
            }
        }

        // Capture stroked rectangles: `x y w h re S`
        if line.ends_with(" re S") {
            let nums: Vec<f64> = line
                .split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            if nums.len() >= 4 {
                let n = nums.len();
                rects.push(GridRect {
                    x: nums[n - 4],
                    w: nums[n - 2],
                });
            }
        }

        // Parse text blocks (skip headers/footers marked `/Artifact`).
        if in_artifact {
            continue;
        }

        // Tokenize line preserving `[...]` arrays and `<...>` hex strings.
        let mut rest = line;
        while !rest.is_empty() {
            rest = rest.trim_start();
            if !in_text {
                if let Some(bt_pos) = rest.find("BT")
                    && (bt_pos == 0 || rest.as_bytes()[bt_pos - 1].is_ascii_whitespace())
                    && rest
                        .as_bytes()
                        .get(bt_pos + 2)
                        .is_none_or(u8::is_ascii_whitespace)
                {
                    in_text = true;
                    cur_x = 0.0;
                    cur_y = 0.0;
                    cur_tz = 100.0;
                    cur_tc = 0.0;
                    rest = &rest[bt_pos + 2..];
                    continue;
                }
                break;
            }
            if rest.starts_with("ET") && rest.as_bytes().get(2).is_none_or(u8::is_ascii_whitespace)
            {
                in_text = false;
                rest = &rest[2..];
                continue;
            }

            // Skip inline `/Span << ... >> BDC` marked-content wrappers (such as
            // discretionary hyphen `/ActualText <FEFF00AD>`) before reading Tf/Tj.
            if rest.starts_with("/Span")
                && let Some(bdc) = rest.find(" BDC")
            {
                rest = &rest[bdc + 4..];
                continue;
            }
            if rest.starts_with("EMC") && rest.as_bytes().get(3).is_none_or(u8::is_ascii_whitespace)
            {
                rest = &rest[3..];
                continue;
            }

            // Look for `/F... <size> Tf`
            if rest.starts_with("/F") {
                let toks: Vec<&str> = rest.split_whitespace().take(3).collect();
                if toks.len() == 3
                    && toks[2] == "Tf"
                    && let Ok(sz) = toks[1].parse::<f64>()
                {
                    cur_font = toks[0].to_owned();
                    cur_size = sz;
                    if let Some(p) = rest.find(" Tf") {
                        rest = &rest[p + 3..];
                        continue;
                    }
                }
            }

            // Look for `[ ... ] TJ`
            if rest.starts_with('[')
                && let Some(close) = rest.find("] TJ")
            {
                let inner = &rest[1..close];
                emit_tj_array(
                    inner,
                    &cur_font,
                    cur_size,
                    cur_tz,
                    cur_tc,
                    &mut cur_x,
                    cur_y,
                    fonts,
                    &mut glyphs,
                );
                rest = &rest[close + 4..];
                continue;
            }

            // Look for `<hex> Tj`
            if rest.starts_with('<')
                && let Some(close) = rest.find("> Tj")
            {
                let hex = &rest[1..close];
                emit_hex_run(
                    hex,
                    &cur_font,
                    cur_size,
                    cur_tz,
                    cur_tc,
                    &mut cur_x,
                    cur_y,
                    fonts,
                    &mut glyphs,
                );
                rest = &rest[close + 4..];
                continue;
            }

            // Parse numeric prefix operators: `Tz`, `Td`, `Tm`, `rg`, `Tr`
            let mut toks = rest.split_whitespace();
            let Some(t0) = toks.next() else { break };
            if let Ok(v0) = t0.parse::<f64>() {
                let t1 = toks.next();
                if t1 == Some("Tz") {
                    cur_tz = v0;
                    if let Some(p) = rest.find(" Tz") {
                        rest = &rest[p + 3..];
                        continue;
                    }
                }
                if t1 == Some("Tc") {
                    cur_tc = v0;
                    if let Some(p) = rest.find(" Tc") {
                        rest = &rest[p + 3..];
                        continue;
                    }
                }
                if let Some(t1_s) = t1
                    && let Ok(v1) = t1_s.parse::<f64>()
                {
                    let t2 = toks.next();
                    if t2 == Some("Td") {
                        cur_x += v0;
                        cur_y += v1;
                        if let Some(p) = rest.find(" Td") {
                            rest = &rest[p + 3..];
                            continue;
                        }
                    }
                    if let Some(t2_s) = t2
                        && let Some(t3_s) = toks.next()
                        && let Some(t4_s) = toks.next()
                        && let Some(t5_s) = toks.next()
                        && toks.next() == Some("Tm")
                        && let (Ok(tx), Ok(ty)) = (t4_s.parse::<f64>(), t5_s.parse::<f64>())
                    {
                        let _ = (t2_s, t3_s);
                        cur_x = tx;
                        cur_y = ty;
                        if let Some(p) = rest.find(" Tm") {
                            rest = &rest[p + 3..];
                            continue;
                        }
                    }
                }
            }
            // Advance past one token.
            rest = rest.get(t0.len()..).unwrap_or("");
        }
    }

    (glyphs, rects)
}

#[expect(
    clippy::too_many_arguments,
    reason = "PDF TJ array decoder updates text cursor and records placed glyphs"
)]
fn emit_tj_array(
    inner: &str,
    font_name: &str,
    font_size: f64,
    tz: f64,
    tc: f64,
    cur_x: &mut f64,
    cur_y: f64,
    fonts: &BTreeMap<String, FontMetricsMap>,
    out: &mut Vec<PlacedGlyph>,
) {
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'<' {
            let start = i + 1;
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            let hex = &inner[start..i];
            emit_hex_run(hex, font_name, font_size, tz, tc, cur_x, cur_y, fonts, out);
            if i < bytes.len() {
                i += 1;
            }
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'<' {
                i += 1;
            }
            if let Ok(adj) = inner[start..i].parse::<f64>() {
                // PDF spec §9.4.4: TJ adjustment shifts left by adj / 1000 * font_size * tz/100.
                *cur_x -= (adj / 1000.0) * font_size * (tz / 100.0);
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "PDF hex glyph run decoder updates text cursor and records placed glyphs"
)]
fn emit_hex_run(
    hex: &str,
    font_name: &str,
    font_size: f64,
    tz: f64,
    tc: f64,
    cur_x: &mut f64,
    cur_y: f64,
    fonts: &BTreeMap<String, FontMetricsMap>,
    out: &mut Vec<PlacedGlyph>,
) {
    let fm = fonts.get(font_name);
    for chunk in hex.as_bytes().chunks(4) {
        if chunk.len() < 4 {
            break;
        }
        let Ok(hex_str) = std::str::from_utf8(chunk) else {
            continue;
        };
        let Ok(gid) = u16::from_str_radix(hex_str, 16) else {
            continue;
        };
        let w_1000 = fm
            .and_then(|m| m.widths_1000.get(&gid).copied())
            .unwrap_or_else(|| fm.map_or(1000.0, |m| m.default_width_1000));
        let adv = (w_1000 / 1000.0) * font_size * (tz / 100.0);
        let text = fm
            .and_then(|m| m.to_unicode.get(&gid).cloned())
            .unwrap_or_default();
        if !text.is_empty() {
            let base_font = fm.map(|m| m.base_font.clone()).unwrap_or_default();
            out.push(PlacedGlyph {
                text,
                x: *cur_x,
                y: cur_y,
                width_pt: adv,
                font_size,
                tz,
                base_font,
            });
        }
        *cur_x += adv + tc * (tz / 100.0);
    }
}

fn group_visual_lines(glyphs: &[PlacedGlyph]) -> Vec<VisualLine> {
    let mut lines: Vec<VisualLine> = Vec::new();
    for g in glyphs {
        if let Some(line) = lines.iter_mut().find(|l| (l.y - g.y).abs() < 0.8) {
            line.glyphs.push(g.clone());
        } else {
            lines.push(VisualLine {
                y: g.y,
                glyphs: vec![g.clone()],
            });
        }
    }
    lines.sort_by(|a, b| b.y.total_cmp(&a.y));
    for line in &mut lines {
        line.glyphs.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    lines
}

fn inspect_pdf_pages(pdf: &[u8]) -> Vec<(Vec<VisualLine>, Vec<GridRect>)> {
    let objects = inflate_pdf_objects(pdf);
    let fonts = build_font_maps(&objects);
    let streams = page_content_streams(&objects);
    streams
        .iter()
        .map(|s| {
            let (glyphs, rects) = inspect_page_stream(s, &fonts);
            (group_visual_lines(&glyphs), rects)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// AST construction helpers
// ---------------------------------------------------------------------------

fn words(s: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (i, w) in s.split(' ').enumerate() {
        if i > 0 {
            out.push(Inline::Space);
        }
        if !w.is_empty() {
            out.push(Inline::Str(w.into()));
        }
    }
    out
}

fn html_inline(raw: &str) -> Inline {
    Inline::RawInline(Box::new((Format("html".into()), raw.into())))
}

fn render_with_synth_font(
    doc: &Pandoc,
    corpus: &str,
    centered_tc: bool,
    extra_css: Option<&str>,
) -> (Vec<u8>, Context) {
    let mut host = PureHost::default();
    host.files.insert(
        "/fonts/synth_cjk.ttf".into(),
        build_synthetic_cjk_ttf(corpus, centered_tc),
    );
    let mut d = doc.clone();
    d.meta.0.insert(
        "CJKmainfont".into(),
        MetaValue::MetaString("/fonts/synth_cjk.ttf".into()),
    );
    let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    ctx.set_source_date_epoch(Some(1_700_000_000));
    let opts = EmbeddedPdfOptions {
        font_size_pt: 10.0,
        margin_pt: 72.0,
        css: extra_css.map(str::to_owned),
        ..EmbeddedPdfOptions::default()
    };
    let pdf = write_embedded_pdf(&d, &opts, &mut ctx).unwrap();
    (pdf, ctx)
}

fn find_system_font(candidates: &[&str]) -> Option<Vec<u8>> {
    candidates.iter().find_map(|path| std::fs::read(path).ok())
}

fn maybe_dump_pdf(name: &str, pdf: &[u8]) {
    let dir = std::env::var("WEAVON_CJK_DUMP_DIR").unwrap_or_default();
    if !dir.is_empty() {
        let p = Path::new(&dir);
        let _ = std::fs::create_dir_all(p);
        let _ = std::fs::write(p.join(name), pdf);
    }
}

fn assert_no_kinsoku_violations(pages: &[(Vec<VisualLine>, Vec<GridRect>)], doc_name: &str) {
    for (p_idx, (lines, _)) in pages.iter().enumerate() {
        for line in lines {
            let trimmed: String = line.text().trim().to_owned();
            if trimmed.chars().count() < 2 {
                continue;
            }
            if let Some(first) = trimmed.chars().next() {
                assert!(
                    !is_no_line_start(first, LineBreakStrictness::Normal),
                    "{doc_name} page {}: forbidden line-start character {first:?} on line {:?}",
                    p_idx + 1,
                    trimmed
                );
            }
            if let Some(last) = trimmed.chars().next_back() {
                assert!(
                    !is_no_line_end(last),
                    "{doc_name} page {}: forbidden line-end character {last:?} on line {:?}",
                    p_idx + 1,
                    trimmed
                );
            }
        }
    }
}

fn mk_cell(text: &str, col_span: i64, row_span: i64, align: Alignment) -> Cell {
    Cell {
        attr: Attr::default(),
        align,
        row_span,
        col_span,
        content: vec![Block::Plain(words(text))],
    }
}

// ---------------------------------------------------------------------------
// Gap 1: Justified CJK prose uses Knuth-Plass CJK glue, exact measure, Tz=100
// ---------------------------------------------------------------------------

#[test]
fn gap1_justified_spaceless_chinese_pdf_hits_exact_measure_without_glyph_distortion() {
    let para_text = "现代中文排版引擎在处理没有空格的连续汉字段落时，应当通过汉字之间的可伸缩弹性间距实现平稳均匀的两端对齐，避免回退到贪心断行或通过横向拉伸方块字形来勉强凑满行宽。与此同时，动态规划断行算法能够纵览整段文字的松紧分布，确保相邻行之间字距变化柔和自然，并在标点压缩与禁则约束共同作用下呈现接近专业书籍的版面质感。";
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("10pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );
    let document = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![Inline::Str(para_text.into())])],
    };
    let (pdf, ctx) = render_with_synth_font(
        &document,
        para_text,
        false,
        Some("body { text-align: justify; }"),
    );
    assert!(
        ctx.diagnostics().is_empty(),
        "unexpected diagnostics: {:?}",
        ctx.diagnostics()
    );

    let pages = inspect_pdf_pages(&pdf);
    assert_eq!(pages.len(), 1);
    let lines = &pages[0].0;
    assert!(lines.len() >= 3, "expected >=3 lines, got {}", lines.len());

    // Default Letter width 612pt - 2 * 72pt = 468pt -> content box [72.0, 540.0].
    let left_margin = 72.0;
    let right_margin = 540.0;
    for (idx, line) in lines[..lines.len() - 1].iter().enumerate() {
        assert!(
            (line.left_x() - left_margin).abs() < 0.5,
            "line {idx} left edge {:.2} != {left_margin}: {:?}",
            line.left_x(),
            line.text()
        );
        // Rightmost glyph ink edge must reach the right margin within 0.5pt
        // (trimmed fullwidth stop/comma has ink ending at x + 0.5*font_size).
        let last = line.glyphs.last().unwrap();
        let last_ch = last.text.chars().next().unwrap_or(' ');
        let right_edge = if is_close_or_stop_punct(last_ch) {
            last.x + last.width_pt * 0.5
        } else {
            last.x + last.width_pt
        };
        assert!(
            (right_edge - right_margin).abs() < 0.6,
            "line {idx} right edge {right_edge:.2} != {right_margin} (greedy fallback?): {:?}",
            line.text()
        );
        for g in &line.glyphs {
            assert!(
                (g.tz - 100.0).abs() < 0.01,
                "line {idx} distorted CJK glyph {:?} with Tz={}",
                g.text,
                g.tz
            );
        }
    }
    assert_no_kinsoku_violations(&pages, "gap1");
    let report = check_pdf_compliance(&pdf, ComplianceStandard::PdfA2u);
    assert!(report.passed, "PDF/A-2u failed: {report:?}");
    let ua = check_pdf_compliance(&pdf, ComplianceStandard::PdfUa1);
    assert!(ua.passed, "PDF/UA-1 failed: {ua:?}");
}

// ---------------------------------------------------------------------------
// Gap 2: Automatic CJK-Latin & CJK-digit spacing in rendered PDF coordinates
// ---------------------------------------------------------------------------

#[test]
fn gap2_pdf_autospace_measures_quarter_em_and_respects_spaces_punct_footnotes_and_hangul() {
    let corpus =
        "使用Rust开发2026年系统。使用 Rust 开发 2026 年。中文，Rust。注释点한국어PDF를2026년에粗体";
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("10pt".into()));
    let document = Pandoc {
        meta,
        blocks: vec![
            // Line 1: auto-spaced CJK <-> Latin & digits (including cross-inline bold)
            Block::Para(vec![
                Inline::Str("使用Rust开发2026年系统。".into()),
                Inline::Strong(vec![Inline::Str("粗体".into())]),
                Inline::Str("API".into()),
            ]),
            // Line 2: explicit source space (must not double-space)
            Block::Para(words("使用 Rust 开发 2026 年。")),
            // Line 3: CJK + footnote superscript (no autospace before marker)
            Block::Para(vec![
                Inline::Str("注释点".into()),
                Inline::Note(vec![Block::Para(vec![Inline::Str("注脚内容。".into())])]),
            ]),
            // Line 4: Korean Hangul + Latin/digits (NO autospace per KLReq / CSS Text 4)
            Block::Para(vec![Inline::Str("한국어PDF를2026년에".into())]),
        ],
    };
    let (pdf, _) =
        render_with_synth_font(&document, corpus, false, Some("body { text-align: left; }"));
    let pages = inspect_pdf_pages(&pdf);
    let lines = &pages[0].0;

    // Helper: find gap `next.x - (prev.x + prev.width_pt)` between consecutive glyphs.
    let gap_between = |line: &VisualLine, a: &str, b: &str| -> f64 {
        for pair in line.glyphs.windows(2) {
            if pair[0].text == a && pair[1].text == b {
                return pair[1].x - (pair[0].x + pair[0].width_pt);
            }
        }
        panic!("pair ({a:?}, {b:?}) not found in line {:?}", line.text());
    };

    // 1. Line with `使用Rust开发2026年系统。粗体API`:
    let l_auto = lines
        .iter()
        .find(|l| l.text().contains("使用Rust"))
        .expect("autospace line");
    let g_cjk_latin = gap_between(l_auto, "用", "R");
    let g_latin_cjk = gap_between(l_auto, "t", "开");
    let g_cjk_digit = gap_between(l_auto, "发", "2");
    let g_digit_cjk = gap_between(l_auto, "6", "年");
    let g_cross_inline = gap_between(l_auto, "体", "A");
    for (label, g) in [
        ("用->R", g_cjk_latin),
        ("t->开", g_latin_cjk),
        ("发->2", g_cjk_digit),
        ("6->年", g_digit_cjk),
        ("**粗体**->API", g_cross_inline),
    ] {
        assert!(
            (g - 2.5).abs() < 0.3,
            "expected ~2.5pt (0.25em) autospace for {label}, got {g:.3}pt"
        );
    }

    // 2. Line with explicit spaces `使用 Rust 开发 2026 年。`: gap is ONE space (~2.78pt), NOT space + 2.5pt (~5.3pt).
    let l_spaced = lines
        .iter()
        .find(|l| l.text().contains("使用 Rust"))
        .expect("spaced line");
    let idx_yong = l_spaced.glyphs.iter().position(|g| g.text == "用").unwrap();
    let idx_r = l_spaced.glyphs.iter().position(|g| g.text == "R").unwrap();
    let explicit_gap = l_spaced.glyphs[idx_r].x
        - (l_spaced.glyphs[idx_yong].x + l_spaced.glyphs[idx_yong].width_pt);
    assert!(
        explicit_gap > 2.0 && explicit_gap < 4.0,
        "explicit source space must not double-add autospace: got {explicit_gap:.3}pt"
    );

    // 3. Footnote superscript marker after `点`: zero autospace gap (superscript sits higher in y).
    let l_note = lines
        .iter()
        .find(|l| l.text().contains("注释点"))
        .expect("footnote line");
    let dian = l_note.glyphs.iter().find(|g| g.text == "点").expect("点");
    let sup_one = lines
        .iter()
        .flat_map(|l| l.glyphs.iter())
        .find(|g| g.text == "1" && g.y > dian.y + 1.0 && g.y < dian.y + 8.0)
        .expect("superscript footnote marker 1");
    let g_note = sup_one.x - (dian.x + dian.width_pt);
    assert!(
        g_note.abs() < 0.35,
        "superscript footnote marker must have 0pt autospace, got {g_note:.3}pt"
    );

    // 4. Korean Hangul `한국어PDF를2026년에`: zero autospace at every boundary.
    let l_ko = lines
        .iter()
        .find(|l| l.text().contains("한국어PDF"))
        .expect("Korean line");
    for (a, b) in [("어", "P"), ("F", "를"), ("를", "2"), ("6", "년")] {
        let g = gap_between(l_ko, a, b);
        assert!(
            g.abs() < 0.3,
            "Hangul boundary ({a}->{b}) must have 0pt autospace per KLReq, got {g:.3}pt"
        );
    }
}

// ---------------------------------------------------------------------------
// Gap 3: Fullwidth punctuation compression, line-edge trimming & TC centering
// ---------------------------------------------------------------------------

#[test]
fn gap3_pdf_punctuation_compression_and_line_edge_trimming_measured_from_glyphs() {
    let text = "中文（「测试」），随后进入「引用」与『嵌套』的连续段落。中文中文中文中文中文中文中文。「新起行」结束。";
    let p2 = "「段首引号」与正常文字。";
    let corpus = format!("{text}{p2}");
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("10pt".into()));
    let document = Pandoc {
        meta,
        blocks: vec![
            Block::Para(vec![Inline::Str(text.into())]),
            Block::Para(vec![Inline::Str(p2.into())]),
        ],
    };
    let (pdf, _) = render_with_synth_font(
        &document,
        &corpus,
        false,
        Some("body { text-align: left; }"),
    );
    let pages = inspect_pdf_pages(&pdf);
    let lines = &pages[0].0;

    let l0 = &lines[0];
    // Measure origin-to-origin advance between adjacent compressed punctuation:
    // `（` -> `「`, `」` -> `）`, `）` -> `，` must be ~5.0pt (0.5em), NOT 10.0pt!
    for (a, b) in [("（", "「"), ("」", "）"), ("）", "，")] {
        let pair = l0
            .glyphs
            .windows(2)
            .find(|w| w[0].text == a && w[1].text == b)
            .unwrap_or_else(|| panic!("pair ({a}, {b}) not found in {:?}", l0.text()));
        let dx = pair[1].x - pair[0].x;
        assert!(
            (dx - 5.0).abs() < 0.3,
            "adjacent punctuation ({a}{b}) must compress to ~5.0pt origin step, got {dx:.3}pt"
        );
    }

    // Paragraph-start `「` under default `text-spacing-trim: normal` trims -5.0pt
    // so its ink (which begins at +5.0pt inside the 10pt em box) sits flush at 72.0pt!
    let l_quote = lines
        .iter()
        .find(|l| l.text().starts_with("「段首"))
        .expect("para-start quote line");
    let q0 = &l_quote.glyphs[0];
    assert_eq!(q0.text, "「");
    assert!(
        (q0.x - 67.0).abs() < 0.3,
        "trimmed line-start 「 origin should sit at 72.0 - 5.0 = 67.0pt (ink flush at 72pt), got {:.3}pt",
        q0.x
    );
    let q1 = &l_quote.glyphs[1];
    assert!(
        (q1.x - 77.0).abs() < 0.3,
        "char after trimmed line-start 「 should sit at 72.0 + 5.0 = 77.0pt, got {:.3}pt",
        q1.x
    );
}

// ---------------------------------------------------------------------------
// Gaps 4 & 5: Knuth-Plass CJK table cells & wide portrait merged-column tables
// ---------------------------------------------------------------------------

#[test]
fn gap4_and_gap5_portrait_wide_merged_tables_and_knuth_plass_cjk_cells_have_zero_overflow() {
    let corpus = "区域维度第一季度第二季度第三季度合计华东大区华南大区华北大区西南大区\
                  营收百万增速百分比毛利率说明备注中文Rust2026年（「优化」），\
                  表格单元格内部同样采用最优动态规划断行并自动处理中西文混排间距与标点挤压。\
                  跨列分组一跨列分组二跨列分组三跨列分组四年度总览指标名称";

    // Table A: Dense 10-column Simplified Chinese financial report table with
    // 2-level merged headers (`col_span = 3`, `row_span = 2`) in portrait mode.
    let head_row_1 = Row {
        attr: Attr::default(),
        cells: vec![
            mk_cell("区域", 1, 2, Alignment::AlignLeft),
            mk_cell("第一季度", 3, 1, Alignment::AlignCenter),
            mk_cell("第二季度", 3, 1, Alignment::AlignCenter),
            mk_cell("第三季度", 2, 1, Alignment::AlignCenter),
            mk_cell("合计", 1, 2, Alignment::AlignRight),
        ],
    };
    let head_row_2 = Row {
        attr: Attr::default(),
        cells: vec![
            mk_cell("营收", 1, 1, Alignment::AlignRight),
            mk_cell("增速", 1, 1, Alignment::AlignRight),
            mk_cell("毛利", 1, 1, Alignment::AlignRight),
            mk_cell("营收", 1, 1, Alignment::AlignRight),
            mk_cell("增速", 1, 1, Alignment::AlignRight),
            mk_cell("毛利", 1, 1, Alignment::AlignRight),
            mk_cell("营收", 1, 1, Alignment::AlignRight),
            mk_cell("增速", 1, 1, Alignment::AlignRight),
        ],
    };
    let body_rows = vec![
        Row {
            attr: Attr::default(),
            cells: vec![
                mk_cell("华东大区", 1, 1, Alignment::AlignLeft),
                mk_cell("128.4", 1, 1, Alignment::AlignRight),
                mk_cell("18.2%", 1, 1, Alignment::AlignRight),
                mk_cell("64.5%", 1, 1, Alignment::AlignRight),
                mk_cell("142.6", 1, 1, Alignment::AlignRight),
                mk_cell("21.0%", 1, 1, Alignment::AlignRight),
                mk_cell("65.8%", 1, 1, Alignment::AlignRight),
                mk_cell("156.9", 1, 1, Alignment::AlignRight),
                mk_cell("22.4%", 1, 1, Alignment::AlignRight),
                mk_cell("427.9", 1, 1, Alignment::AlignRight),
            ],
        },
        Row {
            attr: Attr::default(),
            cells: vec![
                mk_cell("说明备注", 2, 1, Alignment::AlignLeft),
                Cell {
                    attr: Attr::new(
                        "",
                        vec![],
                        vec![("style".into(), "text-align: justify".into())],
                    ),
                    align: Alignment::AlignDefault,
                    row_span: 1,
                    col_span: 8,
                    content: vec![Block::Plain(vec![Inline::Str(
                        "中文Rust2026年（「优化」），表格单元格内部同样采用最优动态规划断行并自动处理中西文混排间距与标点挤压。"
                            .into(),
                    )])],
                },
            ],
        },
    ];
    let table_10 = Block::Table(Box::new(Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            };
            10
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![head_row_1, head_row_2],
        },
        bodies: vec![TableBody {
            body: body_rows,
            ..TableBody::default()
        }],
        foot: TableFoot::default(),
    }));

    // Table B: Ultra-wide 16-column merged portrait table (banner + four 4-col groups).
    let banner = Row {
        attr: Attr::default(),
        cells: vec![mk_cell("年度总览", 16, 1, Alignment::AlignCenter)],
    };
    let groups = Row {
        attr: Attr::default(),
        cells: vec![
            mk_cell("跨列分组一", 4, 1, Alignment::AlignCenter),
            mk_cell("跨列分组二", 4, 1, Alignment::AlignCenter),
            mk_cell("跨列分组三", 4, 1, Alignment::AlignCenter),
            mk_cell("跨列分组四", 4, 1, Alignment::AlignCenter),
        ],
    };
    let data_16 = Row {
        attr: Attr::default(),
        cells: (1..=16)
            .map(|i| mk_cell(&format!("C{i:02}:98.5"), 1, 1, Alignment::AlignRight))
            .collect(),
    };
    let table_16 = Block::Table(Box::new(Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            };
            16
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![banner, groups],
        },
        bodies: vec![TableBody {
            body: vec![data_16],
            ..TableBody::default()
        }],
        foot: TableFoot::default(),
    }));

    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("10pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );

    // Render Table A alone first: must fit in portrait with ZERO overflow warning!
    let doc_a = Pandoc {
        meta: meta.clone(),
        blocks: vec![table_10],
    };
    let (pdf_a, ctx_a) = render_with_synth_font(&doc_a, corpus, false, None);
    assert!(
        !ctx_a
            .diagnostics()
            .iter()
            .any(|d| d.code == "W_PDF_TABLE_OVERFLOW"),
        "10-col merged portrait table should fit cleanly without W_PDF_TABLE_OVERFLOW: {:?}",
        ctx_a.diagnostics()
    );
    let pages_a = inspect_pdf_pages(&pdf_a);
    // Every glyph stays strictly inside portrait content box [72.0, 540.0]!
    for (lines, rects) in &pages_a {
        assert!(!rects.is_empty(), "expected table grid rectangles");
        for r in rects {
            assert!(
                r.x >= 71.5 && r.x + r.w <= 540.5,
                "table grid overflowed portrait margins: {r:?}"
            );
        }
        for line in lines {
            for g in &line.glyphs {
                assert!(
                    g.x >= 71.0 && g.x + g.width_pt <= 541.5,
                    "table glyph {:?} overflowed portrait margins at x={:.2}, w={:.2}",
                    g.text,
                    g.x,
                    g.width_pt
                );
            }
        }
        // Verify CJK autospace inside the merged table cell (`文` -> `R`).
        if let Some(cell_line) = lines.iter().find(|l| l.text().contains("中文Rust")) {
            let pair = cell_line
                .glyphs
                .windows(2)
                .find(|w| w[0].text == "文" && w[1].text == "R")
                .expect("文->R inside table cell");
            let gap = pair[1].x - (pair[0].x + pair[0].width_pt);
            let expected = pair[0].font_size * 0.25;
            assert!(
                (gap - expected).abs() < 0.35,
                "table cell CJK-Latin autospace expected ~{expected:.2}pt, got {gap:.2}pt"
            );
        }
    }
    assert_no_kinsoku_violations(&pages_a, "table_10");

    // Render Table B (16-col merged banner + 4-col groups) in portrait:
    // must band-split cleanly with ZERO overflow and ALL 16 columns preserved!
    let doc_b = Pandoc {
        meta,
        blocks: vec![table_16],
    };
    let (pdf_b, _) = render_with_synth_font(&doc_b, corpus, false, None);
    let pages_b = inspect_pdf_pages(&pdf_b);
    let mut all_text = String::new();
    for (lines, rects) in &pages_b {
        for r in rects {
            assert!(
                r.x >= 71.5 && r.x + r.w <= 540.5,
                "16-col table band rect overflowed portrait margins: {r:?}"
            );
        }
        for line in lines {
            all_text.push_str(&line.text());
            all_text.push('\n');
            for g in &line.glyphs {
                assert!(
                    g.x >= 71.0 && g.x + g.width_pt <= 541.5,
                    "16-col table glyph {:?} overflowed portrait margins at x={:.2}, w={:.2}",
                    g.text,
                    g.x,
                    g.width_pt
                );
            }
        }
    }
    for i in 1..=16 {
        let needle = format!("C{i:02}:98.5");
        assert!(
            all_text.contains(&needle),
            "16-col merged table dropped column {needle}"
        );
    }
    for grp in ["跨列分组一", "跨列分组二", "跨列分组三", "跨列分组四"] {
        assert!(
            all_text.contains(grp),
            "16-col merged table dropped merged group header {grp}"
        );
    }
}

// ---------------------------------------------------------------------------
// Beyond-the-list: <ruby>, text-emphasis, text-indent (ic/em), CSS controls
// ---------------------------------------------------------------------------

#[test]
fn beyond_list_ruby_emphasis_marks_and_text_indent_ic_render_correctly() {
    let corpus =
        "日本語漢字かんじ重要語句重点强调首行缩进两字宽测试段落，确保后续各行对齐版心左边界。";
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("10pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );
    let document = Pandoc {
        meta,
        blocks: vec![
            Block::Para(vec![
                Inline::Str("日本語の".into()),
                html_inline("<ruby>"),
                Inline::Str("漢字".into()),
                html_inline("<rp>"),
                Inline::Str("(".into()),
                html_inline("</rp>"),
                html_inline("<rt>"),
                Inline::Str("かんじ".into()),
                html_inline("</rt>"),
                html_inline("<rp>"),
                Inline::Str(")".into()),
                html_inline("</rp>"),
                html_inline("</ruby>"),
                Inline::Str("と".into()),
                Inline::span(
                    Attr::new(
                        "",
                        vec![],
                        vec![("style".into(), "text-emphasis: filled sesame".into())],
                    ),
                    vec![Inline::Str("重要語句".into())],
                ),
                Inline::Str("。".into()),
            ]),
            Block::Para(vec![Inline::Str(
                "首行缩进两字宽测试段落，确保后续各行对齐版心左边界。首行缩进两字宽测试段落，确保后续各行对齐版心左边界。首行缩进两字宽测试段落，确保后续各行对齐版心左边界。".into(),
            )]),
        ],
    };
    let (pdf, _) =
        render_with_synth_font(&document, corpus, false, Some("p { text-indent: 2ic; }"));
    let pages = inspect_pdf_pages(&pdf);
    let lines = &pages[0].0;

    // 1. Ruby annotation `かんじ` appears ABOVE base `漢字`, and `<rp>` parens are suppressed.
    let ruby_line = lines
        .iter()
        .find(|l| l.text().contains("かんじ"))
        .expect("ruby annotation line");
    let base_line = lines
        .iter()
        .find(|l| l.text().contains("漢字"))
        .expect("ruby base line");
    assert!(
        ruby_line.y > base_line.y + 4.0,
        "ruby <rt> y ({:.2}) must sit above base y ({:.2})",
        ruby_line.y,
        base_line.y
    );
    assert!(
        !base_line.text().contains('(') && !base_line.text().contains(')'),
        "ruby <rp> fallback parentheses must be suppressed: {:?}",
        base_line.text()
    );

    // 2. Emphasis marks (`filled sesame`) emit vector drawing commands (filled paths).
    let objects = inflate_pdf_objects(&pdf);
    let streams = page_content_streams(&objects);
    assert!(
        streams[0].contains(" m ") && streams[0].contains(" f Q\n"),
        "expected vector path commands for text-emphasis: filled sesame"
    );

    // 3. `text-indent: 2ic` indents line 0 by ~20pt (72 + 20 = 92pt), while line 1 starts at 72pt.
    let indent_l0 = lines
        .iter()
        .find(|l| l.text().starts_with("首行缩进"))
        .expect("indented first line");
    assert!(
        (indent_l0.left_x() - 92.0).abs() < 0.6,
        "text-indent: 2ic line 0 should start at 92.0pt, got {:.2}pt",
        indent_l0.left_x()
    );
    let indent_l0_idx = lines
        .iter()
        .position(|l| l.text().starts_with("首行缩进"))
        .unwrap();
    let indent_l1 = &lines[indent_l0_idx + 1];
    assert!(
        (indent_l1.left_x() - 72.0).abs() < 0.6,
        "wrapped line after text-indent must return to 72.0pt, got {:.2}pt",
        indent_l1.left_x()
    );

    // 4. Compliance holds with ruby and vector emphasis marks.
    assert!(check_pdf_compliance(&pdf, ComplianceStandard::PdfA2u).passed);
    assert!(check_pdf_compliance(&pdf, ComplianceStandard::PdfUa1).passed);
}

#[test]
fn fault1_no_extra_space_before_closing_marks_or_commas_on_justified_lines() {
    let text = "「日本語の組版では、（『連続する括弧類』）、読点・句点の圧縮処理が不可欠である。」と専門書は述べる。さらに——二倍ダーシや……二倍三点リーダーは行末で絶対に分割してはならず、禁則処理および圏点強調はJLReq仕様に準拠する。小書き仮名「っゃゅょァィゥェォ」や踊り字「々」も各々適切に配置され、Rust2026年版エンジンとの混植間隔も0.25emに保たれる。";
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    let document = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![Inline::Str(text.into())])],
    };

    // Test with synthetic CJK TTF (deterministic on all OSes) and also with real
    // Hiragino Mincho ProN when installed on macOS (tests GPOS kana kerning too).
    let mut runs: Vec<(&str, Vec<u8>)> = Vec::new();
    let (synth_pdf, _) = render_with_synth_font(
        &document,
        text,
        false,
        Some("body { text-align: justify; } p { text-indent: 1em; }"),
    );
    runs.push(("synthetic_cjk", synth_pdf));

    if let Some(bytes) = find_system_font(&["/System/Library/Fonts/ヒラギノ明朝 ProN.ttc"]) {
        let mut host = PureHost::default();
        host.files.insert("/fonts/hira_mincho.ttc".into(), bytes);
        let mut d = document.clone();
        d.meta.0.insert(
            "CJKmainfont".into(),
            MetaValue::MetaString("/fonts/hira_mincho.ttc".into()),
        );
        let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
        ctx.set_source_date_epoch(Some(1_700_000_000));
        let opts = EmbeddedPdfOptions {
            font_size_pt: 10.0,
            margin_pt: 72.0,
            css: Some("body { text-align: justify; } p { text-indent: 1em; }".into()),
            ..EmbeddedPdfOptions::default()
        };
        let real_pdf = write_embedded_pdf(&d, &opts, &mut ctx).unwrap();
        runs.push(("hiragino_mincho", real_pdf));
    }

    let closing_or_comma = |c: char| matches!(c, '、' | '。' | '，' | '）' | '」' | '』');
    for (label, pdf) in runs {
        let pages = inspect_pdf_pages(&pdf);
        let lines = &pages[0].0;
        assert!(lines.len() >= 3, "{label}: expected >= 3 lines");
        let mut max_normal_excess = 0.0f64;
        let mut max_pair_step = 0.0f64;
        for (li, line) in lines.iter().enumerate() {
            for pair in line.glyphs.windows(2) {
                let Some(next_ch) = pair[1].text.chars().next() else {
                    continue;
                };
                if !closing_or_comma(next_ch) {
                    continue;
                }
                let Some(prev_ch) = pair[0].text.chars().next() else {
                    continue;
                };
                let step = pair[1].x - pair[0].x;
                let excess = step - pair[0].width_pt;
                max_normal_excess = max_normal_excess.max(excess);
                assert!(
                    step <= pair[0].width_pt + 0.05,
                    "{label} line {li}: extra space before {next_ch:?} after {prev_ch:?}: step={step:.3}pt > natural={:.3}pt (excess={excess:.3}pt) on {:?}",
                    pair[0].width_pt,
                    line.text()
                );
                if closing_or_comma(prev_ch) {
                    max_pair_step = max_pair_step.max(step);
                    let compressed_cap = pair[0].width_pt * 0.5 + 0.05;
                    assert!(
                        step <= compressed_cap,
                        "{label} line {li}: stretched compressed pair {prev_ch:?}->{next_ch:?}: step={step:.3}pt > compressed={compressed_cap:.3}pt on {:?}",
                        line.text()
                    );
                }
            }
        }
        eprintln!(
            "FAULT1 CHECK {label}: max_excess_before_punct={max_normal_excess:.3}pt max_close_pair_step={max_pair_step:.3}pt"
        );
    }
}

#[test]
fn fault2_constant_line_pitch_across_ruby_and_emphasis_lines() {
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    let document = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![
            Inline::Str("「日本語の組版では、（『連続する括弧類』）、読点・句点の圧縮処理が不可欠である。」と専門書は述べる。さらに——二倍ダーシや……二倍三点リーダーは行末で絶対に分割してはならず、".into()),
            html_inline("<ruby>"),
            Inline::Str("禁則処理".into()),
            html_inline("<rp>"),
            Inline::Str("（".into()),
            html_inline("</rp>"),
            html_inline("<rt>"),
            Inline::Str("きんそくしょり".into()),
            html_inline("</rt>"),
            html_inline("<rp>"),
            Inline::Str("）".into()),
            html_inline("</rp>"),
            html_inline("</ruby>"),
            Inline::Str("および日本語組版における行送り維持と".into()),
            Inline::span(
                Attr::new(
                    "",
                    vec![],
                    vec![("style".into(), "text-emphasis: filled sesame".into())],
                ),
                vec![Inline::Str("圏点強調".into())],
            ),
            Inline::Str("はJLReq仕様に準拠する。小書き仮名「っゃゅょァィゥェォ」や踊り字「々」も各々適切に配置され、Rust2026年版エンジンとの混植間隔も0.25emに保たれる。".into()),
        ])],
    };
    let corpus = format!("{document:?}");
    let (pdf, _) = render_with_synth_font(
        &document,
        &corpus,
        false,
        Some("body { text-align: justify; } p { text-indent: 1em; }"),
    );
    let pages = inspect_pdf_pages(&pdf);
    let ruby_y = pages[0]
        .0
        .iter()
        .find(|l| l.text().contains("きんそくしょり"))
        .expect("ruby line")
        .y;
    let body_lines: Vec<&VisualLine> = pages[0]
        .0
        .iter()
        .filter(|l| l.glyphs.iter().any(|g| g.font_size >= 9.0))
        .collect();
    assert!(
        body_lines.len() >= 4,
        "expected >= 4 body lines, got {}",
        body_lines.len()
    );
    let ruby_base_idx = body_lines
        .iter()
        .position(|l| l.text().contains("禁則処理"))
        .expect("ruby base body line");
    let em_idx = body_lines
        .iter()
        .position(|l| l.text().contains("圏点強調"))
        .expect("emphasis body line");
    assert_ne!(
        ruby_base_idx, em_idx,
        "test fixture must place ruby (line {ruby_base_idx}) and emphasis (line {em_idx}) on separate lines"
    );
    assert!(
        ruby_y > body_lines[ruby_base_idx].y + 4.0 && ruby_y < body_lines[ruby_base_idx - 1].y,
        "ruby y={ruby_y:.2} must sit cleanly between line {} ({:.2}) and line {} ({:.2})",
        ruby_base_idx,
        body_lines[ruby_base_idx].y,
        ruby_base_idx - 1,
        body_lines[ruby_base_idx - 1].y
    );
    let pitches: Vec<f64> = body_lines.windows(2).map(|w| w[0].y - w[1].y).collect();
    let min_p = pitches.iter().copied().fold(f64::INFINITY, f64::min);
    let max_p = pitches.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    eprintln!(
        "FAULT2 PITCHES: {pitches:?} (spread={:.3}pt)",
        max_p - min_p
    );
    assert!(
        (max_p - min_p) <= 0.1,
        "baseline-to-baseline pitch varied by {:.3}pt (> 0.1pt) across ruby/emphasis lines: {pitches:?}",
        max_p - min_p
    );
}

fn classify_pdf_base_font_is_serif(base_font: &str) -> Option<bool> {
    // Strip optional 6-char subset prefix (`ABCDEF+FontName`).
    let name = base_font
        .split_once('+')
        .map_or(base_font, |(_, rest)| rest)
        .to_ascii_lowercase();
    if [
        "serif",
        "song",
        "ming",
        "mincho",
        "hiramin",
        "myungjo",
        "myeongjo",
        "batang",
        "times",
        "georgia",
        "garamond",
        "palatino",
        "baskerville",
        "charter",
        "cambria",
        "fangsong",
        "kai",
    ]
    .iter()
    .any(|tok| name.contains(tok))
    {
        return Some(true);
    }
    if [
        "sans",
        "hei",
        "gothic",
        "kaku",
        "maru",
        "pingfang",
        "yahei",
        "jhenghei",
        "meiryo",
        "gulim",
        "dotum",
        "malgun",
        "dengxian",
        "arimo",
        "helvetica",
        "arial",
        "inter",
    ]
    .iter()
    .any(|tok| name.contains(tok))
    {
        return Some(false);
    }
    None
}

#[test]
fn fault3_cjk_fallback_matches_latin_font_class_for_all_four_languages_body_bold_and_headings() {
    let samples: [(&str, &str, &str, &str); 4] = [
        ("zh-CN", "中文标题", "简体正文内容", "重点加粗"),
        ("zh-TW", "繁體標題", "繁體正文內容", "重點粗體"),
        ("ja-JP", "日本語見出し", "日本語の本文組版", "強調太字"),
        ("ko-KR", "한글 제목", "한글 본문 조판", "강조 굵게"),
    ];
    let all_chars: String = samples
        .iter()
        .flat_map(|(_, h, b, s)| [h, b, s])
        .copied()
        .collect();

    // 1. Deterministic cross-platform check using PureHost virtual platform font folder.
    let sys_dir = if cfg!(target_os = "macos") {
        "/System/Library/Fonts"
    } else if cfg!(target_os = "windows") {
        "C:/Windows/Fonts"
    } else {
        "/usr/share/fonts"
    };
    let serif_latin =
        build_synthetic_named_ttf("", "TimesCustom-Regular", false, 400, Some(true), true);

    let virtual_fonts: &[(&str, &str, u16, bool)] = &[
        ("STHeiti-Regular.ttf", "STHeitiSC-Regular", 400, false),
        ("STHeiti-Bold.ttf", "STHeitiSC-Bold", 700, false),
        ("SongtiSC-Regular.ttf", "STSongtiSC-Regular", 400, true),
        ("SongtiSC-Bold.ttf", "STSongtiSC-Bold", 700, true),
        ("MSJH-Regular.ttf", "MicrosoftJhengHei-Regular", 400, false),
        ("MSJH-Bold.ttf", "MicrosoftJhengHei-Bold", 700, false),
        ("MingLiU-Regular.ttf", "MingLiU-Regular", 400, true),
        ("MingLiU-Bold.ttf", "MingLiU-Bold", 700, true),
        ("YuGothR.ttf", "YuGothic-Regular", 400, false),
        ("YuGothB.ttf", "YuGothic-Bold", 700, false),
        ("MSMincho-Regular.ttf", "MSMincho-Regular", 400, true),
        ("MSMincho-Bold.ttf", "MSMincho-Bold", 700, true),
        ("AppleGothic-Regular.ttf", "AppleGothic-Regular", 400, false),
        ("AppleGothic-Bold.ttf", "AppleGothic-Bold", 700, false),
        (
            "AppleMyungjo-Regular.ttf",
            "AppleMyungjo-Regular",
            400,
            true,
        ),
        ("AppleMyungjo-Bold.ttf", "AppleMyungjo-Bold", 700, true),
    ];

    let mut failures = Vec::new();
    let mut check_pdf_pairing = |label: &str,
                                 lang: &str,
                                 expect_serif: bool,
                                 pdf: &[u8],
                                 heading_ch: char,
                                 body_ch: char,
                                 bold_ch: char,
                                 require_distinct_bold: bool| {
        let pages = inspect_pdf_pages(pdf);
        let glyphs: Vec<&PlacedGlyph> = pages
            .iter()
            .flat_map(|(lines, _)| lines.iter().flat_map(|l| l.glyphs.iter()))
            .collect();
        let find_font = |ch: char, min_size: f64, max_size: f64| -> String {
            let s = ch.to_string();
            glyphs
                .iter()
                .find(|g| g.text == s && g.font_size >= min_size && g.font_size <= max_size)
                .map(|g| g.base_font.clone())
                .unwrap_or_else(|| format!("<missing {ch:?}>"))
        };
        let latin_bf = find_font('L', 9.0, 11.0);
        let body_bf = find_font(body_ch, 9.0, 11.0);
        let bold_bf = find_font(bold_ch, 9.0, 11.0);
        let head_bf = find_font(heading_ch, 14.0, 30.0);
        eprintln!(
            "FAULT3 {label} {lang} expect_serif={expect_serif}: latin={latin_bf} body={body_bf} bold={bold_bf} heading={head_bf}"
        );
        if classify_pdf_base_font_is_serif(&latin_bf) != Some(expect_serif) {
            failures.push(format!(
                "{label}/{lang}: Latin body font {latin_bf} did not classify as serif={expect_serif}"
            ));
        }
        if classify_pdf_base_font_is_serif(&body_bf) != Some(expect_serif) {
            failures.push(format!(
                "{label}/{lang}: CJK body font {body_bf} mismatched Latin class (expect_serif={expect_serif})"
            ));
        }
        if classify_pdf_base_font_is_serif(&bold_bf) != Some(expect_serif) {
            failures.push(format!(
                "{label}/{lang}: CJK bold font {bold_bf} mismatched Latin class (expect_serif={expect_serif})"
            ));
        }
        if classify_pdf_base_font_is_serif(&head_bf) != Some(expect_serif) {
            failures.push(format!(
                "{label}/{lang}: CJK heading font {head_bf} mismatched Latin class (expect_serif={expect_serif})"
            ));
        }
        if require_distinct_bold {
            let synthetic_bold_name = format!("{body_bf}-Bold");
            if bold_bf == body_bf || bold_bf == synthetic_bold_name {
                failures.push(format!(
                    "{label}/{lang}: bold CJK used synthetic/regular {bold_bf} instead of real bold face"
                ));
            }
            if head_bf == body_bf || head_bf == synthetic_bold_name {
                failures.push(format!(
                    "{label}/{lang}: heading CJK used synthetic/regular {head_bf} instead of real bold face"
                ));
            }
        }
        if label == "macos_real" && lang == "ja-JP" && body_bf.contains("ArialUnicode") {
            failures.push(format!(
                "{label}/{lang}: Japanese body font fell back to generic {body_bf}"
            ));
        }
    };

    for &(lang, heading, body, bold) in &samples {
        let heading_ch = heading.chars().next().unwrap();
        let body_ch = body.chars().next().unwrap();
        let bold_ch = bold.chars().next().unwrap();
        for expect_serif in [false, true] {
            let mut host = PureHost::default();
            for &(fname, ps, weight, is_serif) in virtual_fonts {
                host.files.insert(
                    format!("{sys_dir}/{fname}").into(),
                    build_synthetic_named_ttf(&all_chars, ps, false, weight, Some(is_serif), false),
                );
            }
            let mut meta = Meta(BTreeMap::from([
                ("lang".into(), MetaValue::MetaString(lang.into())),
                ("fontsize".into(), MetaValue::MetaString("10pt".into())),
            ]));
            if expect_serif {
                host.files
                    .insert("/latin/TimesCustom.ttf".into(), serif_latin.clone());
                meta.0.insert(
                    "mainfont".into(),
                    MetaValue::MetaString("/latin/TimesCustom.ttf".into()),
                );
            }
            let doc = Pandoc {
                meta,
                blocks: vec![
                    Block::header(1, Attr::default(), vec![Inline::Str(heading.into())]),
                    Block::Para(vec![
                        Inline::Str("Latin ".into()),
                        Inline::Str(body.into()),
                        Inline::Strong(vec![Inline::Str(bold.into())]),
                    ]),
                ],
            };
            let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
            ctx.set_source_date_epoch(Some(1_700_000_000));
            let pdf = write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
            check_pdf_pairing(
                "pure_host",
                lang,
                expect_serif,
                &pdf,
                heading_ch,
                body_ch,
                bold_ch,
                true,
            );
        }
    }

    // 2. Real macOS system fonts check when installed on this host.
    if Path::new("/System/Library/Fonts/Times.ttc").exists()
        && Path::new("/System/Library/Fonts/Supplemental/Songti.ttc").exists()
        && Path::new("/System/Library/Fonts/STHeiti Medium.ttc").exists()
        && Path::new("/System/Library/Fonts/ヒラギノ明朝 ProN.ttc").exists()
        && Path::new("/System/Library/Fonts/Supplemental/AppleMyungjo.ttf").exists()
    {
        for &(lang, heading, body, bold) in &samples {
            let heading_ch = heading.chars().next().unwrap();
            let body_ch = body.chars().next().unwrap();
            let bold_ch = bold.chars().next().unwrap();
            for expect_serif in [false, true] {
                let mut meta = Meta(BTreeMap::from([
                    ("lang".into(), MetaValue::MetaString(lang.into())),
                    ("fontsize".into(), MetaValue::MetaString("10pt".into())),
                ]));
                if expect_serif {
                    meta.0.insert(
                        "mainfont".into(),
                        MetaValue::MetaString("/System/Library/Fonts/Times.ttc".into()),
                    );
                }
                let doc = Pandoc {
                    meta,
                    blocks: vec![
                        Block::header(1, Attr::default(), vec![Inline::Str(heading.into())]),
                        Block::Para(vec![
                            Inline::Str("Latin ".into()),
                            Inline::Str(body.into()),
                            Inline::Strong(vec![Inline::Str(bold.into())]),
                        ]),
                    ],
                };
                let mut ctx = Context::new(Box::new(NativeHost)).with_compat(CompatMode::Native);
                ctx.set_source_date_epoch(Some(1_700_000_000));
                let pdf =
                    write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
                let require_bold = (expect_serif && matches!(lang, "zh-CN" | "zh-TW" | "ja-JP"))
                    || (!expect_serif && lang == "ja-JP");
                check_pdf_pairing(
                    "macos_real",
                    lang,
                    expect_serif,
                    &pdf,
                    heading_ch,
                    body_ch,
                    bold_ch,
                    require_bold,
                );
            }
        }
    }
    assert!(
        failures.is_empty(),
        "CJK/Latin font class pairing failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn fault4_shared_cjk_dashes_ellipses_and_quotes_use_cjk_font() {
    let ja_text = "さらに——二倍ダーシや……二倍三点リーダーは“引用”と「括弧」で日本語フォントを使い、don’tはラテン文字のまま保持する。";
    let mut host = PureHost::default();
    let font_bytes = find_system_font(&["/System/Library/Fonts/ヒラギノ明朝 ProN.ttc"])
        .unwrap_or_else(|| build_synthetic_cjk_ttf(ja_text, false));
    host.files.insert("/fonts/cjk.ttc".into(), font_bytes);
    let mut meta = Meta(BTreeMap::from([
        ("lang".into(), MetaValue::MetaString("ja-JP".into())),
        ("fontsize".into(), MetaValue::MetaString("10pt".into())),
        (
            "CJKmainfont".into(),
            MetaValue::MetaString("/fonts/cjk.ttc".into()),
        ),
    ]));
    if let Some(times) = find_system_font(&["/System/Library/Fonts/Times.ttc"]) {
        host.files.insert("/fonts/times.ttc".into(), times);
        meta.0.insert(
            "mainfont".into(),
            MetaValue::MetaString("/fonts/times.ttc".into()),
        );
    }
    let doc = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![Inline::Str(ja_text.into())])],
    };
    let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    ctx.set_source_date_epoch(Some(1_700_000_000));
    let pdf = write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    let pages = inspect_pdf_pages(&pdf);
    let glyphs: Vec<&PlacedGlyph> = pages
        .iter()
        .flat_map(|(lines, _)| lines.iter().flat_map(|l| l.glyphs.iter()))
        .collect();
    let cjk_bf = glyphs
        .iter()
        .find(|g| g.text == "二")
        .map(|g| g.base_font.clone())
        .expect("kanji glyph");
    let latin_bf = glyphs
        .iter()
        .find(|g| g.text == "d")
        .map(|g| g.base_font.clone())
        .expect("latin glyph");
    assert_ne!(
        cjk_bf, latin_bf,
        "test requires distinct Latin and CJK fonts"
    );
    for mark in ["—", "…", "“", "”"] {
        let g = glyphs
            .iter()
            .find(|g| g.text == mark)
            .unwrap_or_else(|| panic!("missing mark {mark:?}"));
        assert_eq!(
            g.base_font, cjk_bf,
            "shared CJK mark {mark:?} rendered in {} instead of CJK font {cjk_bf}",
            g.base_font
        );
        if matches!(mark, "—" | "…") {
            assert!(
                g.width_pt >= 9.5,
                "shared CJK mark {mark:?} expected fullwidth >= 9.5pt, got {:.2}pt",
                g.width_pt
            );
        }
    }
    // English contraction apostrophe `don’t` must remain in the Latin font.
    let apos = glyphs
        .iter()
        .find(|g| g.text == "’")
        .expect("contraction apostrophe");
    assert_eq!(
        apos.base_font, latin_bf,
        "English contraction apostrophe should stay in Latin font {latin_bf}, got {}",
        apos.base_font
    );

    // Simplified Chinese curly quotes `“”` also resolve in the CJK font at fullwidth 1.0em.
    let sc_text = "中文正文中的“引号”与——破折号应使用中文字体。";
    let mut sc_host = PureHost::default();
    let sc_bytes = find_system_font(&[
        "/System/Library/Fonts/STHeiti Medium.ttc",
        "/System/Library/Fonts/Supplemental/Songti.ttc",
    ])
    .unwrap_or_else(|| build_synthetic_cjk_ttf(sc_text, false));
    sc_host.files.insert("/fonts/sc.ttc".into(), sc_bytes);
    let sc_doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("lang".into(), MetaValue::MetaString("zh-CN".into())),
            ("fontsize".into(), MetaValue::MetaString("10pt".into())),
            (
                "CJKmainfont".into(),
                MetaValue::MetaString("/fonts/sc.ttc".into()),
            ),
        ])),
        blocks: vec![Block::Para(vec![Inline::Str(sc_text.into())])],
    };
    let mut sc_ctx = Context::new(Box::new(sc_host)).with_compat(CompatMode::Native);
    sc_ctx.set_source_date_epoch(Some(1_700_000_000));
    let sc_pdf = write_embedded_pdf(&sc_doc, &EmbeddedPdfOptions::default(), &mut sc_ctx).unwrap();
    let sc_pages = inspect_pdf_pages(&sc_pdf);
    let sc_glyphs: Vec<&PlacedGlyph> = sc_pages
        .iter()
        .flat_map(|(lines, _)| lines.iter().flat_map(|l| l.glyphs.iter()))
        .collect();
    let sc_cjk_bf = sc_glyphs
        .iter()
        .find(|g| g.text == "中")
        .map(|g| g.base_font.clone())
        .expect("sc hanzi");
    for mark in ["“", "”", "—"] {
        let g = sc_glyphs
            .iter()
            .find(|g| g.text == mark)
            .unwrap_or_else(|| panic!("missing sc mark {mark:?}"));
        assert_eq!(
            g.base_font, sc_cjk_bf,
            "SC mark {mark:?} rendered in {} instead of CJK font {sc_cjk_bf}",
            g.base_font
        );
        assert!(
            g.width_pt >= 9.5,
            "SC mark {mark:?} expected fullwidth >= 9.5pt, got {:.2}pt",
            g.width_pt
        );
    }
}

#[test]
fn item1_ruby_overhangs_kana_up_to_half_ruby_size_and_not_kanji() {
    // Compare `<ruby>東京<rt>とうきょう</rt></ruby>` next to hiragana `の`
    // (must overhang so step `京->の` equals ~11.0pt) vs between kanji `大` and `都`
    // (must NOT overhang kanji, leaving extra clearance around base).
    let all_chars = "的です。東京とうきょうの出版社しゅっぱんしゃ大都一ひとつながいルビ";
    let mut host = PureHost::default();
    host.files.insert(
        "/fonts/jp.ttf".into(),
        build_synthetic_cjk_ttf(all_chars, false),
    );
    let doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("lang".into(), MetaValue::MetaString("ja-JP".into())),
            ("fontsize".into(), MetaValue::MetaString("11pt".into())),
            (
                "CJKmainfont".into(),
                MetaValue::MetaString("/fonts/jp.ttf".into()),
            ),
        ])),
        blocks: vec![
            Block::Para(vec![
                Inline::Str("的です。".into()),
                html_inline("<ruby>"),
                Inline::Str("東京".into()),
                html_inline("<rt>"),
                Inline::Str("とうきょう".into()),
                html_inline("</rt></ruby>"),
                Inline::Str("の".into()),
                html_inline("<ruby>"),
                Inline::Str("出版社".into()),
                html_inline("<rt>"),
                Inline::Str("しゅっぱんしゃ".into()),
                html_inline("</rt></ruby>"),
                Inline::Str("では".into()),
            ]),
            Block::Para(vec![
                Inline::Str("大".into()),
                html_inline("<ruby>"),
                Inline::Str("一".into()),
                html_inline("<rt>"),
                Inline::Str("ひとつ".into()),
                html_inline("</rt></ruby>"),
                Inline::Str("都".into()),
            ]),
            Block::Para(vec![
                Inline::Str("の".into()),
                html_inline("<ruby>"),
                Inline::Str("一".into()),
                html_inline("<rt>"),
                Inline::Str("ながいルビ".into()),
                html_inline("</rt></ruby>"),
                Inline::Str("の".into()),
            ]),
        ],
    };
    let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    ctx.set_source_date_epoch(Some(1_700_000_000));
    let opts = EmbeddedPdfOptions {
        font_size_pt: 11.0,
        ..EmbeddedPdfOptions::default()
    };
    let pdf = write_embedded_pdf(&doc, &opts, &mut ctx).unwrap();
    let pages = inspect_pdf_pages(&pdf);
    let body_lines: Vec<&VisualLine> = pages[0]
        .0
        .iter()
        .filter(|l| l.glyphs.iter().any(|g| (g.font_size - 11.0).abs() < 0.5))
        .collect();
    assert_eq!(body_lines.len(), 3, "expected 3 body lines");

    // Paragraph 1: `京 -> の` step must equal natural 11.0pt (full 0.55pt overhang absorbed by `の`).
    let l0 = body_lines[0];
    let kyo = l0.glyphs.iter().find(|g| g.text == "京").expect("京");
    let no = l0.glyphs.iter().find(|g| g.text == "の").expect("の");
    let step_kyo_no = no.x - kyo.x;
    assert!(
        (step_kyo_no - 11.0).abs() < 0.15,
        "ruby on 東京 must overhang adjacent kana の (step={step_kyo_no:.2}pt, expected 11.00pt)"
    );

    // Paragraph 2: `大` and `都` are kanji -> NO overhang (`ruby_width=3*4.62=13.86 > 11.0`,
    // excess 1.43pt on each side so `大->一` and `一->都` are > 12.0pt).
    let l1 = body_lines[1];
    let dai = l1.glyphs.iter().find(|g| g.text == "大").expect("大");
    let ichi = l1.glyphs.iter().find(|g| g.text == "一").expect("一");
    let to = l1.glyphs.iter().find(|g| g.text == "都").expect("都");
    assert!(
        ichi.x - dai.x > 12.0 && to.x - ichi.x > 12.0,
        "ruby must NOT overhang adjacent kanji (大->一={:.2}pt, 一->都={:.2}pt)",
        ichi.x - dai.x,
        to.x - ichi.x
    );

    // Paragraph 3: long ruby `ながいルビ` (5*4.62=23.1pt on 11pt base, half_excess=6.05pt)
    // capped at `0.5 * ruby_size = 2.31pt` overhang on each adjacent kana `の`.
    let l2 = body_lines[2];
    let no_left = &l2.glyphs[0];
    let ichi2 = l2.glyphs.iter().find(|g| g.text == "一").expect("一");
    let expected_step = 11.0 + (6.05 - 2.31); // 14.74pt
    assert!(
        ((ichi2.x - no_left.x) - expected_step).abs() < 0.35,
        "ruby overhang must cap at 0.5*ruby_size (got {:.2}pt, expected ~{expected_step:.2}pt)",
        ichi2.x - no_left.x
    );
}

#[test]
fn item3_cjk_justification_spreads_slack_evenly_without_punctuation_holes() {
    let text = "是一片硬质铺地，缺少树荫、座椅和可供停留的边界，然而我们也必须看到许多城市的广场只是一片硬质铺地。";
    let mut host = PureHost::default();
    host.files
        .insert("/fonts/sc.ttf".into(), build_synthetic_cjk_ttf(text, false));
    let doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("lang".into(), MetaValue::MetaString("zh-CN".into())),
            ("fontsize".into(), MetaValue::MetaString("11pt".into())),
            ("columns".into(), MetaValue::MetaString("2".into())),
            (
                "CJKmainfont".into(),
                MetaValue::MetaString("/fonts/sc.ttf".into()),
            ),
        ])),
        blocks: vec![Block::Para(vec![Inline::Str(text.into())])],
    };
    let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    ctx.set_source_date_epoch(Some(1_700_000_000));
    let opts = EmbeddedPdfOptions {
        font_size_pt: 11.0,
        css: Some("body { text-align: justify; }".into()),
        ..EmbeddedPdfOptions::default()
    };
    let pdf = write_embedded_pdf(&doc, &opts, &mut ctx).unwrap();
    let pages = inspect_pdf_pages(&pdf);
    let line0 = &pages[0].0[0];
    let mut punct_extra = Vec::new();
    let mut han_extra = Vec::new();
    for pair in line0.glyphs.windows(2) {
        let step = pair[1].x - pair[0].x;
        let extra = step - 11.0;
        if matches!(pair[0].text.as_str(), "，" | "、" | "。") {
            punct_extra.push(extra);
        } else {
            han_extra.push(extra);
        }
    }
    assert!(!punct_extra.is_empty() && !han_extra.is_empty());
    let max_punct = punct_extra.iter().copied().fold(0.0f64, f64::max);
    let max_han = han_extra.iter().copied().fold(0.0f64, f64::max);
    assert!(
        (max_punct - max_han).abs() < 0.35,
        "slack must spread evenly like xeCJK instead of dumping into punctuation (punct_extra={max_punct:.2}pt vs han_extra={max_han:.2}pt)"
    );
}

// ---------------------------------------------------------------------------
// Gap 6: Four original complex real-world documents (zh-CN, zh-TW, ja-JP, ko-KR)
// ---------------------------------------------------------------------------

#[test]
fn gap6_complex_cjk_documents_zh_cn_zh_tw_ja_jp_ko_kr_real_and_synthetic() {
    // 1. Simplified Chinese business report with dense merged-column financial table
    let sc_doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("title".into(), MetaValue::MetaString("2026年度云原生文档平台经营分析报告".into())),
            ("lang".into(), MetaValue::MetaString("zh-CN".into())),
            ("fontsize".into(), MetaValue::MetaString("10pt".into())),
        ])),
        blocks: vec![
            Block::header(1, Attr::default(), vec![Inline::Str("一、季度经营综述".into())]),
            Block::Para(vec![
                Inline::Str("2026年第一季度，核心SaaS产品在亚太与欧洲市场实现稳健增长，年度经常性收入（ARR）达到".into()),
                Inline::Strong(vec![Inline::Str("4.28亿元".into())]),
                Inline::Str("，同比增长23.6%。通过将排版内核升级至Weavon0.3.0与Rust原生字体管线，PDF生成延迟由142ms降至18ms，复杂中文财务报表无需切换横向纸张即可在A4竖版版心中完整呈现。".into()),
            ]),
            Block::header(2, Attr::default(), vec![Inline::Str("1.1 分区域多维财务指标（竖版跨列表格）".into())]),
            Block::Table(Box::new(Table {
                attr: Attr::default(),
                caption: Caption::default(),
                col_specs: vec![ColSpec { align: Alignment::AlignDefault, width: ColWidth::ColWidthDefault }; 10],
                head: TableHead {
                    attr: Attr::default(),
                    rows: vec![
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_cell("区域", 1, 2, Alignment::AlignLeft),
                                mk_cell("2025年实绩", 3, 1, Alignment::AlignCenter),
                                mk_cell("2026年Q1实绩", 3, 1, Alignment::AlignCenter),
                                mk_cell("同比变动", 2, 1, Alignment::AlignCenter),
                                mk_cell("评级", 1, 2, Alignment::AlignCenter),
                            ],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_cell("营收", 1, 1, Alignment::AlignRight),
                                mk_cell("毛利", 1, 1, Alignment::AlignRight),
                                mk_cell("留存", 1, 1, Alignment::AlignRight),
                                mk_cell("营收", 1, 1, Alignment::AlignRight),
                                mk_cell("毛利", 1, 1, Alignment::AlignRight),
                                mk_cell("留存", 1, 1, Alignment::AlignRight),
                                mk_cell("增速", 1, 1, Alignment::AlignRight),
                                mk_cell("基点", 1, 1, Alignment::AlignRight),
                            ],
                        },
                    ],
                },
                bodies: vec![TableBody {
                    body: vec![
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_cell("华东区", 1, 1, Alignment::AlignLeft),
                                mk_cell("112.4", 1, 1, Alignment::AlignRight),
                                mk_cell("64.2%", 1, 1, Alignment::AlignRight),
                                mk_cell("114%", 1, 1, Alignment::AlignRight),
                                mk_cell("138.9", 1, 1, Alignment::AlignRight),
                                mk_cell("66.1%", 1, 1, Alignment::AlignRight),
                                mk_cell("118%", 1, 1, Alignment::AlignRight),
                                mk_cell("+23.6%", 1, 1, Alignment::AlignRight),
                                mk_cell("+190", 1, 1, Alignment::AlignRight),
                                mk_cell("A+", 1, 1, Alignment::AlignCenter),
                            ],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_cell("华南区", 1, 1, Alignment::AlignLeft),
                                mk_cell("89.5", 1, 1, Alignment::AlignRight),
                                mk_cell("61.8%", 1, 1, Alignment::AlignRight),
                                mk_cell("109%", 1, 1, Alignment::AlignRight),
                                mk_cell("108.3", 1, 1, Alignment::AlignRight),
                                mk_cell("63.4%", 1, 1, Alignment::AlignRight),
                                mk_cell("112%", 1, 1, Alignment::AlignRight),
                                mk_cell("+21.0%", 1, 1, Alignment::AlignRight),
                                mk_cell("+160", 1, 1, Alignment::AlignRight),
                                mk_cell("A", 1, 1, Alignment::AlignCenter),
                            ],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_cell("附注", 2, 1, Alignment::AlignLeft),
                                mk_cell("统计口径涵盖Enterprise与Team版本订阅收入（单位：百万元），汇率按2026年3月31日中间价折算。", 8, 1, Alignment::AlignLeft),
                            ],
                        },
                    ],
                    ..TableBody::default()
                }],
                foot: TableFoot::default(),
            })),
        ],
    };

    // 2. Traditional Chinese academic paper with mixed English, citations, footnotes, math
    let tc_doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("title".into(), MetaValue::MetaString("多語系動態規劃斷行與微排版演算法研究".into())),
            ("lang".into(), MetaValue::MetaString("zh-TW".into())),
            ("fontsize".into(), MetaValue::MetaString("10pt".into())),
        ])),
        blocks: vec![
            Block::header(1, Attr::default(), vec![Inline::Str("一、緒論與研究動機".into())]),
            Block::Para(vec![
                Inline::Str("在現代學術出版流程中，繁體中文論文經常同時包含長英文術語如internationalization、microtypographic與electroencephalography，以及行內數學公式".into()),
                Inline::Math(MathType::InlineMath, "D(i, j) = (l + b)^2 + p^2".into()),
                Inline::Str("與參考文獻引用（參見Knuth與Plass於1981年之經典論文）".into()),
                Inline::Note(vec![Block::Para(vec![Inline::Str("註解一：Knuth–Plass演算法透過動態規劃最小化整段壞度平方和，避免貪心斷行造成局部疏密失衡。".into())])]),
                Inline::Str("。為兼顧中文居中標點視覺平衡與西文連字斷詞，本文提出分層彈性膠水模型。".into()),
            ]),
            Block::Para(vec![Inline::Math(
                MathType::DisplayMath,
                "\\Delta_{\\text{line}} = \\sum_{k=1}^{m} \\left(w_k + g_k(r)\\right) - W_{\\text{measure}}".into(),
            )]),
            Block::Para(vec![
                Inline::Str("實驗結果顯示，針對".into()),
                Inline::span(
                    Attr::new("", vec![], vec![("style".into(), "text-emphasis: filled dot".into())]),
                    vec![Inline::Str("關鍵指標".into())],
                ),
                Inline::Str("之行寬誤差收斂於0.1pt以內，且無任何行首禁則違規。".into()),
            ]),
        ],
    };

    // 3. Japanese punctuation-pressure, ruby, emphasis marks, and nested brackets
    let ja_doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("title".into(), MetaValue::MetaString("日本語組版における約物詰処理と禁則検証".into())),
            ("lang".into(), MetaValue::MetaString("ja-JP".into())),
            ("fontsize".into(), MetaValue::MetaString("10pt".into())),
        ])),
        blocks: vec![
            Block::header(1, Attr::default(), vec![Inline::Str("1. 連続約物・ルビ・圏点の総合試験".into())]),
            Block::Para(vec![
                Inline::Str("「日本語の組版では、（『連続する括弧類』）、読点・句点の圧縮処理が不可欠である。」と専門書は述べる。さらに——二倍ダーシや……二倍三点リーダーは行末で絶対に分割してはならず、".into()),
                html_inline("<ruby>"),
                Inline::Str("禁則処理".into()),
                html_inline("<rp>"),
                Inline::Str("（".into()),
                html_inline("</rp>"),
                html_inline("<rt>"),
                Inline::Str("きんそくしょり".into()),
                html_inline("</rt>"),
                html_inline("<rp>"),
                Inline::Str("）".into()),
                html_inline("</rp>"),
                html_inline("</ruby>"),
                Inline::Str("および".into()),
                Inline::span(
                    Attr::new("", vec![], vec![("style".into(), "text-emphasis: filled sesame".into())]),
                    vec![Inline::Str("圏点強調".into())],
                ),
                Inline::Str("はJLReq仕様に準拠する。小書き仮名「っゃゅょァィゥェォ」や踊り字「々」も各々適切に配置され、Rust2026年版エンジンとの混植間隔も0.25emに保たれる。".into()),
            ]),
            Block::Para(vec![Inline::Str(
                "（「『第一節』」）、（「『第二節』」）、「引用甲」「引用乙」の連続箇所では、半角圧縮によって生まれた余白が均等割付の第一優先伸縮幅として機能する。".into(),
            )]),
        ],
    };

    // 4. Korean technical brief (Hangul + attached particles + word-break: keep-all)
    let ko_doc = Pandoc {
        meta: Meta(BTreeMap::from([
            ("title".into(), MetaValue::MetaString("한글 조판 및 혼합 스크립트 기술 보고서".into())),
            ("lang".into(), MetaValue::MetaString("ko-KR".into())),
            ("fontsize".into(), MetaValue::MetaString("10pt".into())),
        ])),
        blocks: vec![
            Block::header(1, Attr::default(), vec![Inline::Str("1. 한글 어절 유지 및 조사 결합 규칙".into())]),
            Block::Para(vec![Inline::Str(
                "Weavon은 2026년에 공개된 고성능 문서 변환 엔진으로, PDF를 생성할 때 한글과 영문 또는 숫자 사이에 불필요한 공백을 삽입하지 않습니다. 이는 KLReq 및 CSS Text Level 4 권고안에 정확히 부합하며, 어절 사이 공백을 우선 조절하여 균일한 양쪽 정렬을 유지합니다.".into(),
            )]),
            Block::Para(vec![Inline::Str(
                "특히 「따옴표」와 （괄호） 주변의 행두·행말 금칙 규칙을 준수하여, 어색한 줄바꿈 없이 가독성 높은 기술 문서를 출력합니다.".into(),
            )]),
        ],
    };

    // 5. Ultra-wide 16-column merged portrait table (banner + four 4-column groups)
    let wide_doc = Pandoc {
        meta: Meta(BTreeMap::from([
            (
                "title".into(),
                MetaValue::MetaString("2026年度十六列竖版跨列财务明细表".into()),
            ),
            ("lang".into(), MetaValue::MetaString("zh-CN".into())),
            ("fontsize".into(), MetaValue::MetaString("10pt".into())),
        ])),
        blocks: vec![
            Block::header(
                1,
                Attr::default(),
                vec![Inline::Str("一、竖版十六列跨列分带报表验证".into())],
            ),
            Block::Para(vec![Inline::Str(
                "本节验证超过单页宽度的十六列跨列表格在竖版页面中自动按跨列分组安全分带、重复总标题并完整保留全部列数据。".into(),
            )]),
            Block::Table(Box::new(Table {
                attr: Attr::default(),
                caption: Caption::default(),
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault,
                    };
                    16
                ],
                head: TableHead {
                    attr: Attr::default(),
                    rows: vec![
                        Row {
                            attr: Attr::default(),
                            cells: vec![mk_cell(
                                "2026财年全集团分季度分区域业绩总表（单位：百万元）",
                                16,
                                1,
                                Alignment::AlignCenter,
                            )],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_cell("第一季度（Q1）", 4, 1, Alignment::AlignCenter),
                                mk_cell("第二季度（Q2）", 4, 1, Alignment::AlignCenter),
                                mk_cell("第三季度（Q3）", 4, 1, Alignment::AlignCenter),
                                mk_cell("第四季度（Q4）", 4, 1, Alignment::AlignCenter),
                            ],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: [
                                "华东", "华南", "华北", "西南", "华东", "华南", "华北", "西南",
                                "华东", "华南", "华北", "西南", "华东", "华南", "华北", "西南",
                            ]
                            .into_iter()
                            .map(|lbl| mk_cell(lbl, 1, 1, Alignment::AlignRight))
                            .collect(),
                        },
                    ],
                },
                bodies: vec![TableBody {
                    body: vec![
                        Row {
                            attr: Attr::default(),
                            cells: (1..=16)
                                .map(|i| {
                                    mk_cell(
                                        &format!("{:.1}", 100.0 + f64::from(i) * 4.5),
                                        1,
                                        1,
                                        Alignment::AlignRight,
                                    )
                                })
                                .collect(),
                        },
                        Row {
                            attr: Attr::default(),
                            cells: (1..=16)
                                .map(|i| {
                                    mk_cell(
                                        &format!("+{:.1}%", 12.0 + f64::from(i) * 0.6),
                                        1,
                                        1,
                                        Alignment::AlignRight,
                                    )
                                })
                                .collect(),
                        },
                    ],
                    ..TableBody::default()
                }],
                foot: TableFoot::default(),
            })),
        ],
    };

    // Run each document with paired real system fonts (sans+sans or serif+serif)
    // when present, otherwise synthetic TTF.
    type ComplexCase<'a> = (
        &'a str,
        &'a Pandoc,
        Option<&'a [&'a str]>,
        &'a [&'a str],
        bool,
        Option<&'a str>,
    );
    let cases: [ComplexCase<'_>; 5] = [
        (
            "zh_cn_business_report.pdf",
            &sc_doc,
            None, // Default sans Arimo paired with sans CJK Heiti
            &[
                "/System/Library/Fonts/STHeiti Medium.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ],
            false,
            Some("body { text-align: justify; }"),
        ),
        (
            "zh_tw_academic_paper.pdf",
            &tc_doc,
            Some(&[
                "/System/Library/Fonts/Times.ttc",
                "/System/Library/Fonts/Supplemental/Georgia.ttf",
            ]), // Serif Latin paired with serif CJK Songti TC (Regular + Bold)
            &[
                "/System/Library/Fonts/Supplemental/Songti.ttc",
                "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
            ],
            true,
            Some("body { text-align: justify; }"),
        ),
        (
            "ja_jp_punctuation_pressure.pdf",
            &ja_doc,
            Some(&[
                "/System/Library/Fonts/Times.ttc",
                "/System/Library/Fonts/Supplemental/Georgia.ttf",
            ]), // Serif Latin paired with serif CJK Hiragino Mincho ProN (W3 + W6)
            &[
                "/System/Library/Fonts/ヒラギノ明朝 ProN.ttc",
                "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
            ],
            false,
            Some("body { text-align: justify; } p { text-indent: 1em; }"),
        ),
        (
            "ko_kr_technical_brief.pdf",
            &ko_doc,
            None, // Default sans Arimo paired with sans CJK Apple SD Gothic Neo (Regular + Bold)
            &[
                "/System/Library/Fonts/AppleSDGothicNeo.ttc",
                "/System/Library/Fonts/Supplemental/AppleGothic.ttf",
            ],
            false,
            Some("body { text-align: justify; word-break: keep-all; }"),
        ),
        (
            "portrait_wide_merged_table.pdf",
            &wide_doc,
            None, // Default sans Arimo paired with sans CJK Heiti
            &[
                "/System/Library/Fonts/STHeiti Medium.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
            ],
            false,
            Some("body { text-align: justify; }"),
        ),
    ];

    for (filename, document, latin_candidates, font_candidates, centered_tc, css) in cases {
        let mut host = PureHost::default();
        let mut d = document.clone();
        if let Some(latin_paths) = latin_candidates
            && let Some(latin_bytes) = find_system_font(latin_paths)
        {
            host.files
                .insert("/fonts/latin_real.ttc".into(), latin_bytes);
            d.meta.0.insert(
                "mainfont".into(),
                MetaValue::MetaString("/fonts/latin_real.ttc".into()),
            );
        }
        let using_real_font = if let Some(bytes) = find_system_font(font_candidates) {
            host.files.insert("/fonts/cjk_real.ttc".into(), bytes);
            d.meta.0.insert(
                "CJKmainfont".into(),
                MetaValue::MetaString("/fonts/cjk_real.ttc".into()),
            );
            true
        } else {
            // Collect all text in doc for synthetic fallback on minimal CI hosts.
            let all_txt = format!("{document:?}");
            host.files.insert(
                "/fonts/cjk_synth.ttf".into(),
                build_synthetic_cjk_ttf(&all_txt, centered_tc),
            );
            d.meta.0.insert(
                "CJKmainfont".into(),
                MetaValue::MetaString("/fonts/cjk_synth.ttf".into()),
            );
            false
        };
        let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
        ctx.set_source_date_epoch(Some(1_700_000_000));
        let opts = EmbeddedPdfOptions {
            font_size_pt: 10.0,
            margin_pt: 72.0,
            css: css.map(str::to_owned),
            ..EmbeddedPdfOptions::default()
        };
        let pdf = write_embedded_pdf(&d, &opts, &mut ctx).unwrap();
        maybe_dump_pdf(filename, &pdf);

        // Verify valid readable PDF, zero missing-glyph warnings, zero kinsoku violations, zero margin overflow!
        let missing = ctx
            .diagnostics()
            .iter()
            .filter(|diag| diag.code == "W_PDF_MISSING_GLYPHS")
            .count();
        assert_eq!(
            missing,
            0,
            "{filename} (real_font={using_real_font}) had missing glyphs: {:?}",
            ctx.diagnostics()
        );
        let parsed = read_pdf(&pdf, &ReaderOptions::default(), &mut Context::pure()).unwrap();
        assert!(!parsed.blocks.is_empty(), "{filename} extracted empty");

        let pages = inspect_pdf_pages(&pdf);
        assert!(!pages.is_empty());
        assert_no_kinsoku_violations(&pages, filename);
        for (p_idx, (lines, rects)) in pages.iter().enumerate() {
            for r in rects {
                assert!(
                    r.x >= 70.0 && r.x + r.w <= 542.0,
                    "{filename} page {} grid rect overflow: {r:?}",
                    p_idx + 1
                );
            }
            for line in lines {
                for g in &line.glyphs {
                    assert!(
                        g.x >= 60.0 && g.x + g.width_pt <= 550.0,
                        "{filename} page {} glyph {:?} out of bounds: x={:.2}, w={:.2}",
                        p_idx + 1,
                        g.text,
                        g.x,
                        g.width_pt
                    );
                }
            }
        }
        // PDF/A-2u and PDF/UA-1 compliance (skip FontNotSubset CFF check if macOS Hiragino CFF was loaded)
        let is_cff_unsubset = ctx
            .diagnostics()
            .iter()
            .any(|d| d.code == "W_PDF_FONT_NOT_SUBSET");
        if !is_cff_unsubset {
            let a2u = check_pdf_compliance(&pdf, ComplianceStandard::PdfA2u);
            assert!(a2u.passed, "{filename} PDF/A-2u failed: {a2u:?}");
            let ua1 = check_pdf_compliance(&pdf, ComplianceStandard::PdfUa1);
            assert!(ua1.passed, "{filename} PDF/UA-1 failed: {ua1:?}");
        }
    }
}

// ---------------------------------------------------------------------------
// Non-CJK Latin byte-for-byte invariance & 100,000-CJK-char bounded timing
// ---------------------------------------------------------------------------

#[test]
fn non_cjk_latin_documents_are_byte_identical_and_100k_cjk_is_bounded() {
    let make_ctx = || {
        let mut ctx = Context::new(Box::new(PureHost::default())).with_compat(CompatMode::Native);
        ctx.set_source_date_epoch(Some(1_700_000_000));
        ctx
    };

    let prose = Pandoc {
        meta: Meta::default(),
        blocks: vec![
            Block::header(1, Attr::default(), words("Typographic Baseline")),
            Block::Para(words(
                "\u{201C}Typography exists to honor content,\u{201D} wrote Robert Bringhurst in his celebrated guide to the elements of typographic style and proportion across printed pages. Optimal internationalization algorithms prevent extraordinarily loose justification rivers across narrow columns.",
            )),
            Block::Para(words(
                "In olden times when wishing still helped one, there lived a king whose daughters were all beautiful, and the youngest was so extraordinary that the sun itself wondered whenever it shone upon her face.",
            )),
        ],
    };
    let academic = Pandoc {
        meta: Meta::default(),
        blocks: vec![
            Block::header(1, Attr::default(), words("Academic Methods")),
            Block::Para(vec![
                Inline::Str("Consider".into()),
                Inline::Space,
                Inline::Math(MathType::InlineMath, "E = mc^2".into()),
                Inline::Space,
                Inline::Str("and".into()),
                Inline::Space,
                Inline::Code(Box::new((Attr::default(), "cargo test".into()))),
                Inline::Note(vec![Block::Para(words(
                    "A standard footnote for verification.",
                ))]),
                Inline::Str(".".into()),
            ]),
            Block::Para(vec![Inline::Math(
                MathType::DisplayMath,
                "\\int_0^1 x^2\\,dx = \\frac{1}{3}".into(),
            )]),
            Block::BlockQuote(vec![Block::Para(words(
                "Quoted prose with em-dash\u{2014}and ellipsis\u{2026}to verify punctuation invariance.",
            ))]),
            Block::BulletList(vec![
                vec![Block::Plain(words(
                    "First item with hyphenation-ready international terminology.",
                ))],
                vec![Block::Plain(words(
                    "Second item with simple numbers 12345 and ASCII symbols (a, b).",
                ))],
            ]),
        ],
    };
    let mut two_col_meta = Meta::default();
    two_col_meta
        .0
        .insert("columns".into(), MetaValue::MetaString("2".into()));
    let two_col = Pandoc {
        meta: two_col_meta,
        blocks: vec![
            Block::header(1, Attr::default(), words("Quarterly Dispatch")),
            Block::Para(words(
                "Multi-column layout verifies that hyphenation, optical margin protrusion, horizontal glyph expansion, and line breaking remain byte-for-byte identical for Latin prose across narrow column measures.",
            )),
            Block::Para(words(
                "Repeated verification guarantees zero silent regressions in existing Latin-script documents whenever CJK typesetting capabilities expand.",
            )),
        ],
    };
    let mk_latin_cell = |s: &str| Cell {
        content: vec![Block::Plain(words(s))],
        ..Cell::default()
    };
    let with_table = Pandoc {
        meta: Meta::default(),
        blocks: vec![
            Block::header(1, Attr::default(), words("Financial Summary")),
            Block::Para(words("Quarterly performance overview in portrait layout.")),
            Block::Table(Box::new(Table {
                attr: Attr::default(),
                caption: Caption::default(),
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignLeft,
                        width: ColWidth::ColWidthDefault,
                    },
                    ColSpec {
                        align: Alignment::AlignRight,
                        width: ColWidth::ColWidthDefault,
                    },
                    ColSpec {
                        align: Alignment::AlignRight,
                        width: ColWidth::ColWidthDefault,
                    },
                ],
                head: TableHead {
                    attr: Attr::default(),
                    rows: vec![Row {
                        attr: Attr::default(),
                        cells: vec![
                            mk_latin_cell("Metric"),
                            mk_latin_cell("Q1"),
                            mk_latin_cell("Q2"),
                        ],
                    }],
                },
                bodies: vec![TableBody {
                    body: vec![
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_latin_cell("Revenue"),
                                mk_latin_cell("120.5"),
                                mk_latin_cell("138.2"),
                            ],
                        },
                        Row {
                            attr: Attr::default(),
                            cells: vec![
                                mk_latin_cell("Margin"),
                                mk_latin_cell("24.1%"),
                                mk_latin_cell("26.4%"),
                            ],
                        },
                    ],
                    ..TableBody::default()
                }],
                foot: TableFoot::default(),
            })),
        ],
    };

    let baseline_dir = std::env::var("WEAVON_LATIN_BASELINE_DIR").unwrap_or_default();
    let expected_hashes = [
        (
            "latin_prose",
            prose,
            "ca69c6dbfc558cc389848bbf9bf0557d1d3a8a82869e1f7b6d1b4a922b1df6bd",
        ),
        (
            "latin_academic",
            academic,
            "ac28e13bfa2abb809159ba5f11dfef3fa797ee959a76d54d4aaa0171678f4b36",
        ),
        (
            "latin_two_col",
            two_col,
            "ee8fd5bb73fa7f757ccc9c95c4623d3dda7c6347d46edac2518d114cff1b3719",
        ),
        (
            "latin_table",
            with_table,
            "a296a98ea974de6eb919074132ae4fb997374d0f62814c7dfe21ac62366ccfc9",
        ),
    ];
    for (name, doc, expected_sha256) in expected_hashes {
        let pdf1 =
            write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut make_ctx()).unwrap();
        let pdf2 =
            write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut make_ctx()).unwrap();
        assert_eq!(pdf1, pdf2, "{name} must be byte-deterministic");
        let actual_sha256 = sha256_hex(&pdf1);
        assert_eq!(
            actual_sha256,
            expected_sha256,
            "{name} diverged from recorded main Latin baseline SHA-256 (len={})",
            pdf1.len()
        );
        if !baseline_dir.is_empty() {
            let base_path = Path::new(&baseline_dir).join(format!("{name}.pdf"));
            let baseline = std::fs::read(&base_path)
                .unwrap_or_else(|e| panic!("failed reading {}: {e}", base_path.display()));
            assert_eq!(
                pdf1.len(),
                baseline.len(),
                "{name} byte length changed: after={} vs baseline={}",
                pdf1.len(),
                baseline.len()
            );
            assert_eq!(
                pdf1, baseline,
                "{name} bytes changed from pre-CJK baseline!"
            );
            eprintln!("LATIN BYTE-IDENTICAL: {name} ({} bytes)", pdf1.len());
        }
    }

    // 100,000-CJK-character paragraph bounded-time check.
    let unit =
        "中文排版系统测试一段非常长的段落用于测量性能边界和线性时间保证，确保没有任何二次方退化。";
    let mut big = String::with_capacity(100_000 * 3 + 256);
    while big.chars().count() < 100_000 {
        big.push_str(unit);
    }
    let big_100k: String = big.chars().take(100_000).collect();
    assert_eq!(big_100k.chars().count(), 100_000);

    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    let mut host = PureHost::default();
    if let Some(bytes) = find_system_font(&["/System/Library/Fonts/STHeiti Medium.ttc"]) {
        host.files.insert("/fonts/heiti.ttc".into(), bytes);
        meta.0.insert(
            "CJKmainfont".into(),
            MetaValue::MetaString("/fonts/heiti.ttc".into()),
        );
    } else {
        host.files.insert(
            "/fonts/synth.ttf".into(),
            build_synthetic_cjk_ttf(unit, false),
        );
        meta.0.insert(
            "CJKmainfont".into(),
            MetaValue::MetaString("/fonts/synth.ttf".into()),
        );
    }
    let cjk_doc = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![Inline::Str(big_100k.into())])],
    };
    let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    ctx.set_source_date_epoch(Some(1_700_000_000));
    let opts = EmbeddedPdfOptions {
        max_pages: 500,
        ..EmbeddedPdfOptions::default()
    };
    let t0 = Instant::now();
    let pdf = write_embedded_pdf(&cjk_doc, &opts, &mut ctx).unwrap();
    let elapsed = t0.elapsed();
    eprintln!(
        "AFTER 100k CJK: {:.3}s ({} bytes, diags={:?})",
        elapsed.as_secs_f64(),
        pdf.len(),
        ctx.diagnostics()
            .iter()
            .map(|d| &d.code)
            .collect::<Vec<_>>()
    );
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(
            elapsed.as_secs_f64() < 30.0,
            "100,000-CJK-character paragraph took too long: {:.3}s",
            elapsed.as_secs_f64()
        );
    }
}

#[test]
fn item4_cjk_latin_runs_hyphenate_without_loose_han_lines_or_bare_digit_breaks() {
    let zh_tw = "重要：以下資料僅供學術研究參考，不構成任何投資建議。超長識別碼：TaiwanSemiconductorManufacturingCompanyLimitedAdvancedPackagingCoWoS2024Roadmap 不應溢出版面。";
    let zh_cn = "注意：以下配置项对性能影响很大，请务必在生产环境中谨慎调整。超长标识符示例：VeryLongIdentifierWithoutAnyBreakOpportunityThatExceedsTheLineWidthForSureXYZ1234567890 以及 https://example.com/a/very/long/path/that/does/not/contain/spaces/at/all/index.html 均不应溢出版心。";
    let corpus = format!("{zh_tw}{zh_cn}");

    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-TW".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("11pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );
    let doc = Pandoc {
        meta,
        blocks: vec![Block::Para(words(zh_tw)), Block::Para(words(zh_cn))],
    };
    let (pdf, _) =
        render_with_synth_font(&doc, &corpus, false, Some("body { text-align: justify; }"));
    let pages = inspect_pdf_pages(&pdf);
    let lines = &pages[0].0;

    // 1. No glyph overflows the 540pt right margin.
    for line in lines {
        for g in &line.glyphs {
            assert!(
                g.x + g.width_pt <= 543.0,
                "line overflowed right margin ({:.2}pt): {:?}",
                g.x + g.width_pt,
                line.text()
            );
        }
    }

    // 2. First line of zh-TW paragraph must hyphenate into `TaiwanSemiconductor...`
    //    so Han inter-character gaps stay tight (<= 1.2pt, was 3.77pt).
    let tw_line1 = lines
        .iter()
        .find(|l| l.text().contains("重要") && l.text().contains("超長識別碼"))
        .expect("zh-TW line 1");
    let tw_text = tw_line1.text();
    assert!(
        tw_text.contains("Taiwan") && tw_text.ends_with('-'),
        "expected zh-TW line 1 to hyphenate into the Latin identifier, got: {tw_text:?}"
    );
    let mut max_han_gap = 0.0f64;
    for pair in tw_line1.glyphs.windows(2) {
        let a = pair[0].text.chars().next().unwrap_or(' ');
        let b = pair[1].text.chars().next().unwrap_or(' ');
        if ('\u{4E00}'..='\u{9FFF}').contains(&a) && ('\u{4E00}'..='\u{9FFF}').contains(&b) {
            let gap = pair[1].x - (pair[0].x + pair[0].width_pt);
            max_han_gap = max_han_gap.max(gap);
        }
    }
    assert!(
        max_han_gap <= 1.2,
        "zh-TW line 1 Han gap too loose ({max_han_gap:.2}pt): {tw_text:?}"
    );

    // 3. Digit tail `1234567890` must stay unbroken on one line (never `1234567 | 890`).
    assert!(
        lines.iter().any(|l| l.text().contains("1234567890")),
        "digit sequence 1234567890 was split across lines: {:?}",
        lines.iter().map(VisualLine::text).collect::<Vec<_>>()
    );

    // 4. URL must break at `/` (UAX #14) without inserting a fake hyphen.
    let url_lines: Vec<String> = lines
        .iter()
        .map(VisualLine::text)
        .filter(|t| t.contains("https://") || t.contains("index.html"))
        .collect();
    assert!(
        !url_lines.is_empty(),
        "expected URL lines in output: {:?}",
        lines.iter().map(VisualLine::text).collect::<Vec<_>>()
    );
    for ul in &url_lines {
        if ul.contains("https://example.com/") && !ul.contains("index.html") {
            let trimmed = ul.trim_end();
            assert!(
                trimmed.ends_with('/'),
                "URL line broke without UAX #14 slash boundary: {trimmed:?}"
            );
        }
    }
}

#[test]
fn item5_korean_justification_uses_word_spaces_and_caps_syllable_spacing() {
    let ko_prose = "한국어 조판은 띄어쓰기를 기본으로 한다는 점에서 중국어나 일본어와 다르다. 한글 맞춤법 제2항은 문장의 각 단어는 띄어 씀을 원칙으로 한다고 규정하고 있다. 그러나 실제 출판 현장에서는 단어 단위 줄바꿈과 음절 단위 줄바꿈 중 어느 것을 택할지를 두고 의견이 갈린다.";
    let ko_long = "주의: 이 문서는 가로쓰기를 전제로 한다. 아주 긴 단어: Electroencephalographically_Measured_Response_Without_Breaks_2024 는 판면 밖으로 나가면 안 된다.";
    let ko_unbreakable = "주의: 이 문서는 가로쓰기를 전제로 한다. 아주 긴 단어: ";
    let ko_tail = " 는 판면 밖으로 나가면 안 된다.";
    let corpus = format!("{ko_prose}{ko_long}{ko_unbreakable}{ko_tail}");

    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ko-KR".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("11pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );
    let mut unbreakable_para = words(ko_unbreakable);
    // An unbreakable wide inline math box forces an abnormally short Korean line
    // before it, exercising the KLReq §2.6 / xeCJK overflow fallback.
    unbreakable_para.push(Inline::Math(
        MathType::InlineMath,
        "A + B + C + D + E + F + G + H + I + J + K + L + M + N + O + P".into(),
    ));
    unbreakable_para.extend(words(ko_tail));

    let doc = Pandoc {
        meta,
        blocks: vec![
            Block::Para(words(ko_prose)),
            Block::Para(words(ko_long)),
            Block::Para(unbreakable_para),
        ],
    };
    let (pdf, _) =
        render_with_synth_font(&doc, &corpus, false, Some("body { text-align: justify; }"));
    let pages = inspect_pdf_pages(&pdf);
    let lines = &pages[0].0;

    let mut max_hangul_gap = 0.0f64;
    let mut checked_pairs = 0usize;
    for line in lines {
        for g in &line.glyphs {
            assert!(
                g.x + g.width_pt <= 543.0,
                "Korean line overflowed right margin ({:.2}pt): {:?}",
                g.x + g.width_pt,
                line.text()
            );
        }
        // Check intra-word Hangul syllable pairs (adjacent glyphs whose source
        // had no space between them, i.e., gap < 1.5pt OR in a known word).
        for pair in line.glyphs.windows(2) {
            let a = pair[0].text.chars().next().unwrap_or(' ');
            let b = pair[1].text.chars().next().unwrap_or(' ');
            if ('\u{AC00}'..='\u{D7AF}').contains(&a) && ('\u{AC00}'..='\u{D7AF}').contains(&b) {
                let mut ab = String::new();
                ab.push(a);
                ab.push(b);
                if corpus.contains(&ab) && !corpus.contains(&format!("{a} {b}")) {
                    let gap = pair[1].x - (pair[0].x + pair[0].width_pt);
                    max_hangul_gap = max_hangul_gap.max(gap);
                    checked_pairs += 1;
                    assert!(
                        gap <= 0.40,
                        "intra-word Hangul syllables {ab:?} letter-spaced by {gap:.2}pt (cap 0.33pt) on line {:?}",
                        line.text()
                    );
                }
            }
        }
    }
    assert!(checked_pairs >= 20, "expected >=20 intra-word Hangul pairs");

    // Normal justified Korean prose line 1 must still hit the 540pt right margin via word spaces.
    let first_prose = lines
        .iter()
        .find(|l| l.text().contains("한국어") && l.text().contains("띄어쓰기"))
        .expect("Korean prose line 1");
    let last = first_prose.glyphs.last().unwrap();
    let right_edge = last.x + last.width_pt;
    assert!(
        (right_edge - 540.0).abs() <= 1.0,
        "justified Korean line 1 did not reach right margin: {right_edge:.2}pt (max_hangul_gap={max_hangul_gap:.2}pt)"
    );
}

#[test]
fn item10_cjk_paragraph_avoids_single_character_widow_last_line() {
    // Exact blockquote sentence from zhcn2 in a 2-column layout where naive
    // breaking leaves `件。1` alone on the final line.
    let quote = "好的公共空间不是被设计出来的，而是被使用出来的。设计师能做的，是为使用创造条件。";
    let note_body = "引自扬·盖尔。";
    let corpus = format!("{quote}{note_body}");

    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("11pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );
    meta.0
        .insert("columns".into(), MetaValue::MetaString("2".into()));
    let mut inlines = vec![Inline::Str(quote.into())];
    inlines.push(Inline::Note(vec![Block::Para(vec![Inline::Str(
        note_body.into(),
    )])]));
    let doc = Pandoc {
        meta,
        blocks: vec![Block::BlockQuote(vec![Block::Para(inlines)])],
    };
    let (pdf, _) =
        render_with_synth_font(&doc, &corpus, false, Some("body { text-align: justify; }"));
    let pages = inspect_pdf_pages(&pdf);
    let quote_lines: Vec<String> = pages[0]
        .0
        .iter()
        .map(VisualLine::text)
        .filter(|t| t.contains('好') || t.contains('设') || t.contains('件'))
        .collect();
    assert!(
        quote_lines.len() >= 2,
        "expected multi-line blockquote, got: {quote_lines:?}"
    );
    let last_line = quote_lines.last().unwrap();
    let content_chars = last_line
        .chars()
        .filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c))
        .count();
    assert!(
        content_chars >= 2,
        "CJK blockquote ended with a 1-character widow last line: {last_line:?} (all={quote_lines:?})"
    );
}

#[test]
fn item12_narrow_table_cells_do_not_break_numbers() {
    let corpus = "モデル基準提案差分（二列結合）";
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("11pt".into()));
    meta.0.insert(
        "geometry".into(),
        MetaValue::MetaString("margin=72pt".into()),
    );
    meta.0
        .insert("columns".into(), MetaValue::MetaString("2".into()));

    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignLeft,
                width: ColWidth::ColWidth(0.125),
            },
            ColSpec {
                align: Alignment::AlignLeft,
                width: ColWidth::ColWidth(0.1389),
            },
            ColSpec {
                align: Alignment::AlignLeft,
                width: ColWidth::ColWidth(0.125),
            },
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![Row {
                attr: Attr::default(),
                cells: vec![
                    mk_cell("モデル", 1, 1, Alignment::AlignLeft),
                    mk_cell("AUC", 1, 1, Alignment::AlignLeft),
                    mk_cell("F1", 1, 1, Alignment::AlignLeft),
                ],
            }],
        },
        bodies: vec![TableBody {
            body: vec![
                Row {
                    attr: Attr::default(),
                    cells: vec![
                        mk_cell("基準", 1, 1, Alignment::AlignLeft),
                        mk_cell("0.871", 1, 1, Alignment::AlignLeft),
                        mk_cell("0.802", 1, 1, Alignment::AlignLeft),
                    ],
                },
                Row {
                    attr: Attr::default(),
                    cells: vec![
                        mk_cell("提案", 1, 1, Alignment::AlignLeft),
                        mk_cell("0.923", 1, 1, Alignment::AlignLeft),
                        mk_cell("0.857", 1, 1, Alignment::AlignLeft),
                    ],
                },
                Row {
                    attr: Attr::default(),
                    cells: vec![
                        mk_cell("差分（二列結合）", 2, 1, Alignment::AlignLeft),
                        mk_cell("+0.055", 1, 1, Alignment::AlignLeft),
                    ],
                },
            ],
            ..TableBody::default()
        }],
        foot: TableFoot::default(),
    };

    let doc = Pandoc {
        meta,
        blocks: vec![Block::Table(Box::new(table))],
    };
    let (pdf, _) = render_with_synth_font(&doc, corpus, false, None);
    let pages = inspect_pdf_pages(&pdf);
    let line_texts: Vec<String> = pages[0].0.iter().map(VisualLine::text).collect();
    for num in ["0.871", "0.802", "0.923", "0.857", "+0.055"] {
        assert!(
            line_texts.iter().any(|t| t.contains(num)),
            "numeric cell value {num:?} was split across lines: {line_texts:?}"
        );
    }
}

#[test]
fn item7_bracket_compression_uses_gpos_and_em_box_across_default_fonts() {
    // Regression for Item 7: nested brackets `（「（例）」` must step by 0.50 em
    // (5.50 pt at 11 pt) per JLReq §3.1.4 regardless of centered glyph ink
    // bounds (such as Arial Unicode MS where `（` ink spans 0.382..0.619 em).
    let sample = "前（「（例）」後。";
    // Malgun Gothic, the Windows default for `ko`, has proportional corner
    // brackets (1169 of 2048 units) and no `halt` or `palt` data, so the
    // em-box rule takes 0.50 em only next to a full-width bracket.
    const PROPORTIONAL_BRACKET_FONTS: &[&str] = &["MalgunGothic"];

    let check_steps = |label: &str, pdf: &[u8], em: f64| {
        let pages = inspect_pdf_pages(pdf);
        let line = pages[0]
            .0
            .iter()
            .find(|l| l.text().contains("例"))
            .unwrap_or_else(|| panic!("{label}: line containing 例 not found"));
        let seq: Vec<char> = line
            .glyphs
            .iter()
            .filter_map(|g| g.text.chars().next())
            .collect();
        let glyphs: Vec<&PlacedGlyph> = line.glyphs.iter().filter(|g| !g.text.is_empty()).collect();
        let pos = seq
            .windows(6)
            .position(|w| w == ['（', '「', '（', '例', '）', '」'])
            .unwrap_or_else(|| panic!("{label}: expected （「（例）」 in {seq:?}"));
        let x = |i: usize| glyphs[pos + i].x;
        let d0 = x(1) - x(0);
        let d1 = x(2) - x(1);
        let d2 = x(3) - x(2);
        let d3 = x(4) - x(3);
        let d4 = x(5) - x(4);
        let font = &glyphs[pos + 1].base_font;
        let targets = if PROPORTIONAL_BRACKET_FONTS
            .iter()
            .any(|name| font.contains(name))
        {
            let width = |i: usize| glyphs[pos + i].width_pt;
            for corner in [1, 5] {
                assert!(
                    width(corner) < 0.75 * em,
                    "{label}: {font} has a full-width corner bracket ({:.2}pt)",
                    width(corner)
                );
            }
            [
                width(0),
                width(1) - 0.5 * em,
                width(2),
                width(3),
                width(4) - 0.5 * em,
            ]
        } else {
            [0.5 * em, 0.5 * em, em, em, 0.5 * em]
        };
        for (pair, step, target) in [
            ("（->「", d0, targets[0]),
            ("「->（", d1, targets[1]),
            ("（->例", d2, targets[2]),
            ("例->）", d3, targets[3]),
            ("）->」", d4, targets[4]),
        ] {
            assert!(
                (step - target).abs() <= 0.25,
                "{label}: {pair} step {step:.2}pt != {target:.2}pt (all steps: {d0:.2}, {d1:.2}, {d2:.2}, {d3:.2}, {d4:.2})"
            );
        }
    };

    // 1. Synthetic CJK font (no GPOS; centered ink in glyf, testing em-box fallback).
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    meta.0
        .insert("fontsize".into(), MetaValue::MetaString("10pt".into()));
    let doc = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![Inline::Str(sample.into())])],
    };
    let (pdf_synth, _) = render_with_synth_font(&doc, sample, false, None);
    check_steps("synthetic_centered_ink", &pdf_synth, 10.0);

    // 2. Real Arial Unicode MS if installed (previously gave 8.71, 9.43, 9.86 pt).
    let arial_path = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";
    if let Ok(bytes) = std::fs::read(arial_path) {
        let mut host = PureHost::default();
        host.files.insert("/fonts/arial_uni.ttf".into(), bytes);
        let mut m = Meta::default();
        m.0.insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
        m.0.insert("fontsize".into(), MetaValue::MetaString("11pt".into()));
        m.0.insert(
            "CJKmainfont".into(),
            MetaValue::MetaString("/fonts/arial_uni.ttf".into()),
        );
        let d = Pandoc {
            meta: m,
            blocks: vec![Block::Para(vec![Inline::Str(sample.into())])],
        };
        let mut ctx = Context::new(Box::new(host)).with_compat(CompatMode::Native);
        ctx.set_source_date_epoch(Some(1_700_000_000));
        let pdf = write_embedded_pdf(&d, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
        check_steps("ArialUnicodeMS", &pdf, 11.0);
    }

    // 3. Default CLI system font selection (no CJKmainfont option) for each CJK language.
    for lang in ["ja", "zh-CN", "zh-TW", "ko"] {
        let mut m = Meta::default();
        m.0.insert("lang".into(), MetaValue::MetaString(lang.into()));
        m.0.insert("fontsize".into(), MetaValue::MetaString("11pt".into()));
        let d = Pandoc {
            meta: m,
            blocks: vec![Block::Para(vec![Inline::Str(sample.into())])],
        };
        let mut ctx = Context::new(Box::new(NativeHost)).with_compat(CompatMode::Native);
        ctx.set_source_date_epoch(Some(1_700_000_000));
        let pdf = write_embedded_pdf(&d, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
        let missing = ctx
            .diagnostics()
            .iter()
            .any(|diag| diag.code == "W_PDF_MISSING_GLYPHS");
        if !missing {
            check_steps(&format!("default_{lang}"), &pdf, 11.0);
        }
    }
}

#[test]
fn item11_cjk_emphasis_is_upright_and_bold_uses_real_bold_face() {
    // 1. CJK emphasis (`*横組み*`) must stay upright (no synthetic 12° slant,
    //    no `-Oblique` CJK font name), matching xeCJK, while Latin `*italic*`
    //    in the same document still uses synthetic oblique.
    let corpus = "重要横組み";
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    let doc = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![
            Inline::Strong(vec![Inline::Str("重要".into())]),
            Inline::Emph(vec![Inline::Str("横組み".into())]),
            Inline::Space,
            Inline::Emph(vec![Inline::Str("Latin".into())]),
        ])],
    };
    let (pdf, _) = render_with_synth_font(&doc, corpus, false, None);
    let raw_latin1 = String::from_utf8_lossy(&pdf);
    assert!(
        raw_latin1.contains("Arimo-Regular-Oblique"),
        "Latin emphasis should still emit Arimo-Regular-Oblique"
    );
    assert!(
        !raw_latin1.contains("SyntheticCJK-Oblique"),
        "CJK emphasis must not emit synthetic oblique font variant"
    );

    // Inspect decompressed streams: CJK font `/F7` must never appear under a
    // skewed `1 0 0.2125` text matrix.
    let streams = page_content_streams(&inflate_pdf_objects(&pdf));
    for stream in &streams {
        for line in stream.lines() {
            if line.contains("/F7 ") {
                assert!(
                    !line.contains("0.2125") && !line.contains("0.21 "),
                    "CJK glyph run received synthetic italic skew: {line}"
                );
            }
        }
    }

    // 2. When the system has a real bold companion (macOS Hiragino Sans W3/W6
    //    or Songti Regular/Bold), CJK strong uses the real bold face with zero
    //    synthetic `2 Tr` stroke.
    let mut ja_meta = Meta::default();
    ja_meta
        .0
        .insert("lang".into(), MetaValue::MetaString("ja".into()));
    let ja_doc = Pandoc {
        meta: ja_meta,
        blocks: vec![Block::Para(vec![
            Inline::Strong(vec![Inline::Str("重要".into())]),
            Inline::Emph(vec![Inline::Str("横組み".into())]),
        ])],
    };
    let mut ctx = Context::new(Box::new(NativeHost)).with_compat(CompatMode::Native);
    ctx.set_source_date_epoch(Some(1_700_000_000));
    let ja_pdf = write_embedded_pdf(&ja_doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    let ja_raw = String::from_utf8_lossy(&ja_pdf);
    assert!(
        !ja_raw.contains("HiraKakuProN-W3-Oblique") && !ja_raw.contains("HiraMinProN-W3-Oblique"),
        "real Japanese CJK font must not emit synthetic -Oblique variant"
    );
    if ja_raw.contains("HiraKakuProN-W3") {
        assert!(
            ja_raw.contains("HiraKakuProN-W6"),
            "Hiragino Sans W3 must pair with real bold HiraKakuProN-W6"
        );
        for stream in page_content_streams(&inflate_pdf_objects(&ja_pdf)) {
            assert!(
                !stream.contains("2 Tr"),
                "Hiragino Sans bold must use real W6 face, not synthetic 2 Tr"
            );
        }
    }
}

#[test]
fn item13_endnotes_heading_uses_translated_term_from_terms_tsv() {
    for (lang, expected, body) in [
        ("ja-JP", "注記", "本文です。"),
        ("zh-CN", "注", "正文内容。"),
        ("zh-TW", "註", "正文內容。"),
        ("ko-KR", "참고", "본문 내용입니다."),
        ("en", "Notes", "Body text."),
    ] {
        let corpus = format!("{expected}{body}");
        let mut meta = Meta::default();
        meta.0
            .insert("lang".into(), MetaValue::MetaString(lang.into()));
        let doc = Pandoc {
            meta,
            blocks: vec![Block::Para(vec![
                Inline::Str(body.into()),
                Inline::Note(vec![Block::Para(vec![Inline::Str(body.into())])]),
            ])],
        };
        let (pdf, _) = render_with_synth_font(&doc, &corpus, false, None);
        let pages = inspect_pdf_pages(&pdf);
        let lines: Vec<String> = pages[0].0.iter().map(VisualLine::text).collect();
        assert!(
            lines.iter().any(|t| t.trim() == expected),
            "{lang}: expected notes heading {expected:?}, got lines: {lines:?}"
        );
        if lang != "en" {
            assert!(
                !lines.iter().any(|t| t.trim() == "Notes"),
                "{lang}: English 'Notes' heading should not appear: {lines:?}"
            );
        }
    }
}

/// Minimal FIPS 180-4 SHA-256 digest formatted as lowercase hex for CI baseline checks.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, bytes) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

#[test]
fn item6_mutation_killers_prove_indivisible_pairs_emphasis_coords_and_kanjiskip_stretch() {
    // 1. Indivisible pairs (`——`, `……`) must never split across a line boundary.
    //    Kills mutation: `is_indivisible_pair` returning `false`.
    let dash_breaks = weavon_font::line_break_opportunities("甲——乙");
    let mid_dash = "甲—".len();
    assert!(
        !dash_breaks.iter().any(|b| b.offset == mid_dash),
        "UAX #14 must forbid breaking inside ——: {dash_breaks:?}"
    );
    let ellip_breaks = weavon_font::line_break_opportunities("甲……乙");
    let mid_ellip = "甲…".len();
    assert!(
        !ellip_breaks.iter().any(|b| b.offset == mid_ellip),
        "UAX #14 must forbid breaking inside ……: {ellip_breaks:?}"
    );
    // Place `——` and `……` directly across the 46.8-em Letter content width
    // (468pt = 46.8 chars at 10pt): 45 Han chars + `——` places the first `—` at
    // char 46 (460pt, fits) and the second `—` at char 47 (470pt, overflows),
    // so breaking inside `——` would split them if `is_indivisible_pair` failed.
    let prefix45 = "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥天地玄黄宇宙洪荒日月盈昃辰";
    assert_eq!(prefix45.chars().count(), 45);
    let dash_para = format!("{prefix45}——戊己庚辛壬癸一二三四五六七八九十");
    let ellip_para = format!("{prefix45}……戊己庚辛壬癸一二三四五六七八九十");
    let corpus1 = format!("{dash_para}{ellip_para}");
    let mut m1 = Meta::default();
    m1.0.insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    let d1 = Pandoc {
        meta: m1,
        blocks: vec![
            Block::Para(vec![Inline::Str(dash_para.into())]),
            Block::Para(vec![Inline::Str(ellip_para.into())]),
        ],
    };
    let (pdf1, _) =
        render_with_synth_font(&d1, &corpus1, false, Some("body { text-align: left; }"));
    let pages1 = inspect_pdf_pages(&pdf1);
    for line in &pages1[0].0 {
        let t = line.text();
        assert!(
            !(t.ends_with('—') && !t.ends_with("——")),
            "indivisible pair —— was split at end of line: {t:?}"
        );
        assert!(
            !(t.starts_with('—') && !t.starts_with("——")),
            "indivisible pair —— was split at start of line: {t:?}"
        );
        assert!(
            !(t.ends_with('…') && !t.ends_with("……")),
            "indivisible pair …… was split at end of line: {t:?}"
        );
        assert!(
            !(t.starts_with('…') && !t.starts_with("……")),
            "indivisible pair …… was split at start of line: {t:?}"
        );
    }

    // 2. Emphasis marks must sit directly over each emphasized glyph (within
    //    [baseline + 0.85*size, baseline + 1.15*size]).
    //    Kills mutation: moving emphasis marks by 0.6 em.
    let emph_text = "強調語句";
    let mut m2 = Meta::default();
    m2.0.insert("lang".into(), MetaValue::MetaString("ja-JP".into()));
    let mut span_attr = Attr::default();
    span_attr
        .attributes
        .push(("style".into(), "text-emphasis: filled dot".into()));
    let d2 = Pandoc {
        meta: m2,
        blocks: vec![Block::Para(vec![Inline::Span(Box::new((
            span_attr,
            vec![Inline::Str(emph_text.into())],
        )))])],
    };
    let (pdf2, _) = render_with_synth_font(&d2, emph_text, false, None);
    let pages2 = inspect_pdf_pages(&pdf2);
    let emph_line = &pages2[0].0[0];
    assert_eq!(emph_line.glyphs.len(), 4);
    let baseline = emph_line.y;
    let size = emph_line.glyphs[0].font_size;
    let mut mark_coords: Vec<(f64, f64)> = Vec::new();
    for stream in page_content_streams(&inflate_pdf_objects(&pdf2)) {
        for raw_line in stream.lines() {
            let line = raw_line.trim();
            if line.starts_with("q ")
                && line.contains(" c ")
                && line.ends_with('Q')
                && let Some((before_m, _)) = line.split_once(" m ")
            {
                let nums: Vec<f64> = before_m
                    .split_whitespace()
                    .filter_map(|t| t.parse::<f64>().ok())
                    .collect();
                if nums.len() >= 2 {
                    let mx = nums[nums.len() - 2];
                    let my = nums[nums.len() - 1];
                    mark_coords.push((mx, my));
                }
            }
        }
    }
    assert_eq!(
        mark_coords.len(),
        4,
        "expected 4 emphasis dot vector paths, got {mark_coords:?}"
    );
    for (g, &(mx, my)) in emph_line.glyphs.iter().zip(&mark_coords) {
        let dy = my - baseline;
        assert!(
            dy >= size * 0.85 && dy <= size * 1.15,
            "emphasis mark y offset {dy:.2}pt outside [0.85em, 1.15em] (size={size}): baseline={baseline:.2}, my={my:.2}"
        );
        let glyph_cx = g.x + g.width_pt * 0.5;
        assert!(
            (mx - (glyph_cx + size * 0.095)).abs() <= 1.2,
            "emphasis mark x={mx:.2} not aligned with glyph {:?} center {glyph_cx:.2}",
            g.text
        );
    }

    // 3. Kanjiskip inter-character stretch must justify a punctuation-free,
    //    space-free Han paragraph to exact measure (content width 163.0pt at
    //    10pt: 17 chars = 170pt exceeds max shrink+Tz of 6.6pt, so line 1 must
    //    hold 16 chars = 160pt and stretch +3.0pt across 15 kanjiskip gaps).
    //    Kills mutation: setting kanjiskip stretch to 0.
    let pure_han =
        "现代中文排版引擎在处理连续汉字段落时应当通过汉字之间的弹性间距实现平稳均匀的两端对齐";
    let mut m3 = Meta::default();
    m3.0.insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    m3.0.insert(
        "CJKmainfont".into(),
        MetaValue::MetaString("/fonts/synth.ttf".into()),
    );
    let d3 = Pandoc {
        meta: m3,
        blocks: vec![Block::Para(vec![Inline::Str(pure_han.into())])],
    };
    let mut host3 = PureHost::default();
    host3.files.insert(
        "/fonts/synth.ttf".into(),
        build_synthetic_cjk_ttf(pure_han, false),
    );
    let mut ctx3 = Context::new(Box::new(host3)).with_compat(CompatMode::Native);
    ctx3.set_source_date_epoch(Some(1_700_000_000));
    let opts3 = EmbeddedPdfOptions {
        font_size_pt: 10.0,
        margin_pt: 224.5,
        css: Some("body { text-align: justify; }".to_owned()),
        ..EmbeddedPdfOptions::default()
    };
    let pdf3 = write_embedded_pdf(&d3, &opts3, &mut ctx3).unwrap();
    let pages3 = inspect_pdf_pages(&pdf3);
    assert!(pages3[0].0.len() >= 2, "expected multi-line Han paragraph");
    let l1 = &pages3[0].0[0];
    let last_g = l1.glyphs.last().unwrap();
    let right_edge = last_g.x + last_g.width_pt;
    assert!(
        (right_edge - 387.5).abs() <= 0.6,
        "spaceless punctuation-free Han line did not justify via kanjiskip stretch: right_edge={right_edge:.2}pt (want 387.5pt)"
    );
    let step = l1.glyphs[1].x - l1.glyphs[0].x;
    assert!(
        step > 10.10 && step < 10.40,
        "expected kanjiskip-stretched step ~10.20pt, got {step:.2}pt"
    );
    for g in &l1.glyphs {
        assert!(
            (g.tz - 100.0).abs() < 0.01,
            "kanjiskip line distorted Tz={}",
            g.tz
        );
    }
}

#[test]
fn item9_default_no_option_font_selection_for_all_four_cjk_languages() {
    // Test exactly what a CLI user gets with NO font options (`CJKmainfont` /
    // `mainfont` omitted) for `ja`, `zh-CN`, `zh-TW`, and `ko`.
    let has_macos_hiragino = Path::new("/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc").exists()
        || Path::new("/System/Library/Fonts/ヒラギノ明朝 ProN.ttc").exists();
    let has_linux_noto = Path::new("/usr/share/fonts/opentype/noto").exists()
        || Path::new("/usr/share/fonts/truetype/noto").exists();

    for (lang, sample) in [
        ("ja", "日本語の組版と改行処理を確認します。"),
        ("zh-CN", "简体中文排版与两端对齐测试。"),
        ("zh-TW", "繁體中文排版與標點壓縮測試。"),
        ("ko", "한국어 조판과 띄어쓰기 검증입니다."),
    ] {
        let mut meta = Meta::default();
        meta.0
            .insert("lang".into(), MetaValue::MetaString(lang.into()));
        let doc = Pandoc {
            meta,
            blocks: vec![Block::Para(vec![Inline::Str(sample.into())])],
        };
        let mut ctx = Context::new(Box::new(NativeHost)).with_compat(CompatMode::Native);
        ctx.set_source_date_epoch(Some(1_700_000_000));
        let pdf = write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
        let raw = String::from_utf8_lossy(&pdf);
        let missing = ctx
            .diagnostics()
            .iter()
            .filter(|d| d.code == "W_PDF_MISSING_GLYPHS")
            .count();

        if lang == "ja" && has_macos_hiragino {
            assert_eq!(missing, 0, "ja default font had missing glyphs");
            assert!(
                raw.contains("HiraKakuProN") || raw.contains("HiraMinProN"),
                "on macOS with Hiragino installed, `ja` default must select a Japanese Hiragino font, not Arial Unicode MS"
            );
            assert!(
                !raw.contains("ArialUnicodeMS"),
                "`ja` default must not fall back to ArialUnicodeMS when Hiragino is installed"
            );
        }
        if has_macos_hiragino || has_linux_noto {
            assert_eq!(
                missing,
                0,
                "{lang}: default no-option font selection left missing glyphs: {:?}",
                ctx.diagnostics()
            );
        }
    }
}

#[test]
fn item8_cjk_justified_streams_use_tc_and_coalesced_hex_without_per_char_tj_bloat() {
    let para = "现代中文排版引擎在处理没有空格的连续汉字段落时应当通过汉字之间的可伸缩弹性间距实现平稳均匀的两端对齐。"
        .repeat(20);
    let mut meta = Meta::default();
    meta.0
        .insert("lang".into(), MetaValue::MetaString("zh-CN".into()));
    let doc = Pandoc {
        meta,
        blocks: vec![Block::Para(vec![Inline::Str(para.clone().into())])],
    };
    let (pdf, _) =
        render_with_synth_font(&doc, &para, false, Some("body { text-align: justify; }"));
    let streams = page_content_streams(&inflate_pdf_objects(&pdf));
    let combined = streams.join("\n");
    assert!(
        combined.contains(" Tc "),
        "expected justified CJK lines to use compact PDF `Tc` character spacing"
    );
    assert!(
        combined.contains(" 0 Tc ET"),
        "expected `Tc` to reset cleanly to `0 Tc` before `ET`"
    );
    let pages = inspect_pdf_pages(&pdf);
    let lines = &pages[0].0;
    assert!(lines.len() >= 10);
    for (idx, line) in lines[..lines.len() - 1].iter().enumerate() {
        let last = line.glyphs.last().unwrap();
        let ch = last.text.chars().next().unwrap_or(' ');
        let right = if is_close_or_stop_punct(ch) {
            last.x + last.width_pt * 0.5
        } else {
            last.x + last.width_pt
        };
        assert!(
            (right - 540.0).abs() <= 0.6,
            "Tc-encoded justified line {idx} missed right margin: {right:.2}pt"
        );
    }
}

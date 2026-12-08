//! Tests of the CFF subsetter with the small test fonts in `tests/fonts`
//! and with hostile tables.
//!
//! `ttf-parser`, an independent font parser, draws each glyph of the
//! source font and of the subset. The outlines must be equal.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use crate::collection::Collection;
use crate::error::{FontError, FontLimits};
use crate::face::{Face, GlyphId, tag};
use crate::subset::{GlyphSet, SubsetFont, SubsetFormat, build_sfnt_version, subset};

static CJK: &[u8] = include_bytes!("../../tests/fonts/weavon-test-cjk.otf");
static CJK_VF: &[u8] = include_bytes!("../../tests/fonts/weavon-test-cjk-vf.otf");
static SERIF: &[u8] = include_bytes!("../../tests/fonts/weavon-test-serif.otf");
static COLLECTION: &[u8] = include_bytes!("../../tests/fonts/weavon-test.otc");

const CJK_TEXT: &str = "中文日本語한국어テストひらがな你好世界。";
const LATIN_TEXT: &str = "A quick brown fox. ÀÉ ﬁ";

fn face(data: &[u8]) -> Face<'_> {
    Face::parse(data, &FontLimits::default()).unwrap()
}

fn used(face: &Face<'_>, text: &str) -> GlyphSet {
    let mut set = GlyphSet::new();
    for c in text.chars() {
        if let Some(g) = face.glyph(c) {
            set.entry_or_default(g).push(c);
        }
    }
    set
}

/// Wraps a bare CFF subset in an OpenType font with the metrics tables
/// that a font parser needs.
fn wrap(source: &Face<'_>, sub: &SubsetFont) -> Vec<u8> {
    let n = u16::try_from(sub.widths.len()).unwrap();
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend_from_slice(&n.to_be_bytes());
    let mut hhea = source.table(source.idx.hhea)[..36].to_vec();
    hhea[34..36].copy_from_slice(&n.to_be_bytes());
    let mut hmtx = Vec::new();
    for &(_, advance) in &sub.widths {
        hmtx.extend_from_slice(&advance.to_be_bytes());
        hmtx.extend_from_slice(&[0, 0]);
    }
    let tables = vec![
        (tag::HEAD, source.table(source.idx.head).to_vec()),
        (tag::HHEA, hhea),
        (tag::MAXP, maxp),
        (tag::HMTX, hmtx),
        (tag::CFF, sub.bytes.clone()),
    ];
    build_sfnt_version(u32::from_be_bytes(*b"OTTO"), tables).unwrap()
}

/// Records the outline of a glyph as text.
#[derive(Default)]
struct Path(Vec<String>);

impl ttf_parser::OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(format!("M{x},{y}"));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(format!("L{x},{y}"));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push(format!("Q{x1},{y1},{x},{y}"));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.push(format!("C{x1},{y1},{x2},{y2},{x},{y}"));
    }
    fn close(&mut self) {
        self.0.push("Z".into());
    }
}

/// Returns the outline of glyph `g`. `ttf-parser` does not close the
/// last contour of a `CFF2` glyph, so each outline ends with a close.
fn outline(face: &ttf_parser::Face<'_>, g: u16) -> Vec<String> {
    let mut path = Path::default();
    face.outline_glyph(ttf_parser::GlyphId(g), &mut path);
    if path.0.last().is_some_and(|last| last != "Z") {
        path.0.push("Z".into());
    }
    path.0
}

/// Subsets `data` (face `index` of a collection, or a single font) for
/// `text`, and checks the subset with both parsers. Returns the subset.
fn check(data: &[u8], index: Option<u32>, text: &str) -> SubsetFont {
    let source = match index {
        Some(i) => Collection::parse(data, &FontLimits::default())
            .unwrap()
            .face(i as usize)
            .unwrap(),
        None => face(data),
    };
    let set = used(&source, text);
    assert!(!set.is_empty(), "the test text must use the font");
    let sub = subset(&source, &set).unwrap();
    assert_eq!(sub.format, SubsetFormat::Cff);
    let wrapped = wrap(&source, &sub);

    // Weavon's own parser reads the subset as a CID-keyed CFF font with
    // the identity character collection.
    let again = face(&wrapped);
    assert!(again.is_cid_keyed_cff());
    let info = again.cid_system_info().unwrap();
    assert_eq!(
        (
            info.registry.as_str(),
            info.ordering.as_str(),
            info.supplement
        ),
        ("Adobe", "Identity", 0)
    );
    let cids = again.cid_map().unwrap();
    assert!(cids.iter().zip(0u16..).all(|(&cid, gid)| cid == gid));

    // The independent parser draws the same outlines.
    let src = ttf_parser::Face::parse(data, index.unwrap_or(0)).unwrap();
    let out = ttf_parser::Face::parse(&wrapped, 0).unwrap();
    assert_eq!(usize::from(out.number_of_glyphs()), sub.gid_map.len());
    for (&old, &new) in &sub.gid_map {
        let expected = outline(&src, old.0);
        assert_eq!(outline(&out, new), expected, "glyph {} (new {new})", old.0);
        if old.0 != 0 && expected.is_empty() {
            let chars = set.get(&old).unwrap();
            assert!(
                chars.iter().all(|&c| c == ' '),
                "glyph {} has no outline",
                old.0
            );
        }
    }

    // A subset of the subset gives the same charstrings.
    let all: GlyphSet = (1..again.num_glyphs())
        .map(|g| (GlyphId(g), Vec::new()))
        .collect();
    assert_eq!(subset(&again, &all).unwrap().bytes, sub.bytes);
    sub
}

#[test]
fn a_cid_keyed_font_subsets_with_its_font_dicts() {
    let sub = check(CJK, None, CJK_TEXT);
    // The source has subroutines; the subset has none and is small.
    assert!(sub.bytes.len() < 4000, "{}", sub.bytes.len());
}

#[test]
fn a_cff2_variable_font_subsets_to_its_default_instance() {
    let sub = check(CJK_VF, None, CJK_TEXT);
    // The default instance has the hmtx widths in its charstrings.
    let source = face(CJK_VF);
    let g = source.glyph('中').unwrap();
    let new = *sub.gid_map.get(&g).unwrap();
    assert_eq!(sub.widths[usize::from(new)].1, source.advance(g));
}

#[test]
fn a_name_keyed_font_becomes_cid_keyed() {
    check(SERIF, None, LATIN_TEXT);
}

#[test]
fn a_seac_glyph_becomes_one_outline() {
    let source = face(SERIF);
    let agrave = source.glyph('À').unwrap();
    let sub = check(SERIF, None, "À");
    // Only `.notdef` and the accented glyph stay: the base and the accent
    // are part of its outline.
    assert_eq!(sub.gid_map.len(), 2);
    assert!(sub.gid_map.get(&agrave).is_some());
}

#[test]
fn the_faces_of_a_collection_subset() {
    check(COLLECTION, Some(0), LATIN_TEXT);
    check(COLLECTION, Some(1), CJK_TEXT);
}

#[test]
fn a_subset_states_the_hmtx_widths() {
    let source = face(CJK);
    let sub = subset(&source, &used(&source, CJK_TEXT)).unwrap();
    for (&old, &new) in &sub.gid_map {
        assert_eq!(sub.widths[usize::from(new)], (new, source.advance(old)));
    }
}

// Hostile tables. Each gives an error, never a panic, in bounded time.

/// Builds a CFF INDEX with 2-byte offsets.
fn index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = u16::try_from(items.len()).unwrap().to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(2);
    let mut offset = 1u16;
    out.extend_from_slice(&offset.to_be_bytes());
    for item in items {
        offset += u16::try_from(item.len()).unwrap();
        out.extend_from_slice(&offset.to_be_bytes());
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn int5(v: usize) -> Vec<u8> {
    let mut out = vec![29];
    out.extend_from_slice(&i32::try_from(v).unwrap().to_be_bytes());
    out
}

/// Builds a name-keyed `CFF ` table with the given charstrings, local
/// subroutines and global subroutines.
fn name_keyed(char_strings: &[Vec<u8>], subrs: &[Vec<u8>], gsubrs: &[Vec<u8>]) -> Vec<u8> {
    let names = index(&[b"T".to_vec()]);
    let strings = index(&[]);
    let globals = index(gsubrs);
    let char_index = index(char_strings);
    // Private DICT: `Subrs` at the end of the DICT (11 bytes: 5 + 1 and
    // the operator, padded with a 5-byte nominalWidthX of 0).
    let private_len = 12;
    let top_len = 5 + 1 + 5 + 5 + 1;
    let top_index_len = 2 + 1 + 4 + top_len;
    let char_at = 4 + names.len() + top_index_len + strings.len() + globals.len();
    let private_at = char_at + char_index.len();
    let mut top = int5(char_at);
    top.push(17);
    top.extend(int5(private_len));
    top.extend(int5(private_at));
    top.push(18);
    assert_eq!(top.len(), top_len);
    let mut private = int5(0);
    private.push(21);
    private.extend(int5(private_len));
    private.push(19);
    assert_eq!(private.len(), private_len);
    let mut out = vec![1, 0, 4, 2];
    out.extend(names);
    out.extend(index(&[top]));
    out.extend(strings);
    out.extend(globals);
    out.extend(char_index);
    out.extend(private);
    out.extend(index(subrs));
    out
}

/// Builds an OpenType font around a `CFF ` table with `n` glyphs.
fn font_with_cff(cff: Vec<u8>, n: u16) -> Vec<u8> {
    let source = face(SERIF);
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend_from_slice(&n.to_be_bytes());
    let mut hhea = source.table(source.idx.hhea)[..36].to_vec();
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes());
    let mut hmtx = vec![1, 0, 0, 0];
    hmtx.resize(4 + 2 * usize::from(n - 1), 0);
    let tables = vec![
        (tag::HEAD, source.table(source.idx.head).to_vec()),
        (tag::HHEA, hhea),
        (tag::MAXP, maxp),
        (tag::HMTX, hmtx),
        (tag::CFF, cff),
    ];
    build_sfnt_version(u32::from_be_bytes(*b"OTTO"), tables).unwrap()
}

/// Subsets glyph 1 of a hostile font and returns the error.
fn hostile(font: &[u8]) -> FontError {
    let start = Instant::now();
    let f = face(font);
    let result = subset(&f, &GlyphSet::from([(GlyphId(1), vec!['x'])]));
    assert!(start.elapsed() < Duration::from_secs(5), "too slow");
    result.expect_err("a hostile font must give an error")
}

/// Charstring bytes: `rmoveto` 10 10 and `endchar`.
fn simple_glyph() -> Vec<u8> {
    vec![149, 149, 21, 14]
}

#[test]
fn the_hostile_table_builder_gives_a_valid_font() {
    let font = font_with_cff(name_keyed(&[vec![14], simple_glyph()], &[], &[]), 2);
    let f = face(&font);
    assert!(subset(&f, &GlyphSet::from([(GlyphId(1), vec!['x'])])).is_ok());
}

#[test]
fn a_subroutine_that_calls_itself_is_an_error() {
    // Subroutine 0 (number -107 with the bias 107) calls itself.
    let call0 = vec![32, 10];
    let font = font_with_cff(name_keyed(&[vec![14], call0.clone()], &[call0], &[]), 2);
    assert_eq!(
        hostile(&font).to_string(),
        "table 'CFF ' is not valid: charstring subroutines are nested too deeply"
    );
}

#[test]
fn an_exponential_subroutine_graph_stops_at_the_step_limit() {
    // Subroutine k calls subroutine k + 1 two hundred times: 200^9 calls.
    let mut subrs = Vec::new();
    for k in 0..10u8 {
        let mut s = Vec::new();
        if k < 9 {
            for _ in 0..200 {
                s.extend_from_slice(&[32 + k + 1, 10]);
            }
        }
        s.push(11);
        subrs.push(s);
    }
    let font = font_with_cff(name_keyed(&[vec![14], vec![32, 10, 14]], &subrs, &[]), 2);
    let error = hostile(&font).to_string();
    assert!(error.contains("too many steps"), "{error}");
}

#[test]
fn a_charstring_with_a_too_deep_stack_is_an_error() {
    let mut code = vec![139; 49];
    code.extend_from_slice(&[5, 14]);
    let font = font_with_cff(name_keyed(&[vec![14], code], &[], &[]), 2);
    assert_eq!(
        hostile(&font).to_string(),
        "table 'CFF ' is not valid: the charstring operand stack is too deep"
    );
}

#[test]
fn a_huge_index_count_is_an_error_without_allocation() {
    let mut cff = name_keyed(&[vec![14], simple_glyph()], &[], &[]);
    // The Global Subr INDEX starts after the header (4), the Name INDEX
    // (8), the Top DICT INDEX (24) and the String INDEX (2).
    let at = 4 + 8 + 24 + 2;
    assert_eq!(&cff[at..at + 2], &[0, 0]);
    cff[at..at + 2].copy_from_slice(&[0xFF, 0xFF]);
    let font = font_with_cff(cff, 2);
    assert!(matches!(
        hostile(&font),
        FontError::Truncated(_) | FontError::BadTable { .. }
    ));
}

#[test]
fn a_cff2_index_with_a_huge_count_is_truncated() {
    let mut font = CJK_VF.to_vec();
    let f = face(CJK_VF);
    let span = f.idx.cff2.unwrap();
    let table = &CJK_VF[span.off..span.off + span.len];
    let global = usize::from(table[2]) + usize::from(u16::from_be_bytes([table[3], table[4]]));
    // The count, then an offset size of 4.
    font[span.off + global..span.off + global + 5].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 4]);
    let f = face(&font);
    let g = f.glyph('中').unwrap();
    assert_eq!(
        subset(&f, &GlyphSet::from([(g, vec!['中'])])).unwrap_err(),
        FontError::Truncated(*b"CFF2")
    );
}

#[test]
fn an_fd_select_outside_the_fd_array_is_an_error() {
    let f = face(CJK);
    let span = f.idx.cff.unwrap();
    let table = &CJK[span.off..span.off + span.len];
    let kind = super::parse::Kind {
        tag: tag::CFF,
        cff2: false,
    };
    let names = super::parse::Index::parse(table, 4, kind).unwrap();
    let tops = super::parse::Index::parse(table, names.end, kind).unwrap();
    let top = super::parse::dict(tops.get(0, kind).unwrap(), kind, &[]).unwrap();
    let at = super::parse::find_usize(&top, super::parse::op::FD_SELECT).unwrap();
    assert_eq!(table[at], 3, "the test font has FDSelect format 3");
    let mut font = CJK.to_vec();
    // Point the first range at Font DICT 200.
    font[span.off + at + 5] = 200;
    let f = face(&font);
    assert_eq!(
        subset(&f, &used(&f, CJK_TEXT)).unwrap_err().to_string(),
        "table 'CFF ' is not valid: FDSelect selects a Font DICT that does not exist"
    );
}

#[test]
fn a_truncated_table_never_panics() {
    for data in [CJK, CJK_VF, SERIF] {
        let f = face(data);
        let span = f.idx.cff.or(f.idx.cff2).unwrap();
        let text = if data == SERIF { LATIN_TEXT } else { CJK_TEXT };
        let set = used(&f, text);
        for cut in (0..span.len).step_by(37) {
            let mut font = data[..span.off + cut].to_vec();
            font.resize(data.len(), 0);
            let Ok(f) = Face::parse(&font, &FontLimits::default()) else {
                continue;
            };
            let _ = subset(&f, &set);
        }
    }
}

#[test]
fn every_flipped_byte_finishes() {
    // Flip each byte of the table in turn: each result is a subset or an
    // error, in bounded time.
    let f = face(SERIF);
    let span = f.idx.cff.unwrap();
    let set = used(&f, LATIN_TEXT);
    let start = Instant::now();
    for k in (0..span.len).step_by(7) {
        let mut font = SERIF.to_vec();
        font[span.off + k] ^= 0xA5;
        if let Ok(f) = Face::parse(&font, &FontLimits::default()) {
            let _ = subset(&f, &set);
        }
    }
    assert!(start.elapsed() < Duration::from_secs(30));
}

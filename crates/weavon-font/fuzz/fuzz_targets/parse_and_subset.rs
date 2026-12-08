#![no_main]
//! Parses arbitrary bytes as a font. When the parse succeeds, each lookup,
//! each outline and a subset must finish without a panic, and a TrueType
//! subset must parse again.

use libfuzzer_sys::fuzz_target;
use weavon_font::{
    Collection, Direction, Face, FaceData, FaceStyle, FontLimits, FontStack, GlyphId, GlyphSet,
    PathSink, SubsetFormat, shape, subset,
};

/// A sink that drops all segments.
struct Null;

impl PathSink for Null {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn cubic_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

/// Small limits keep each run fast.
const LIMITS: FontLimits = FontLimits {
    max_font_bytes: 1 << 20,
    max_collection_bytes: 1 << 20,
    max_collection_faces: 16,
    max_glyphs: 4096,
    max_composite_depth: 8,
    max_table_count: 64,
};

const TEXT: &str = "Aé Ω∑ אב سلام لا ﬁ 日本";

fuzz_target!(|data: &[u8]| {
    if let Ok(collection) = Collection::parse(data, &LIMITS) {
        for index in 0..collection.len() {
            let _ = collection.face(index);
        }
        let _ = collection.best_match(FaceStyle::BOLD);
    }
    let Ok(face) = Face::parse(data, &LIMITS) else {
        return;
    };
    let _ = face.style();
    let _ = face.cid_map();
    if let Ok(sfnt) = face.standalone_sfnt() {
        let _ = Face::parse(&sfnt, &LIMITS);
    }
    let _ = face.metrics();
    let _ = face.family_name();
    let _ = face.postscript_name();
    let mut used = GlyphSet::new();
    for c in TEXT.chars() {
        if let Some(g) = face.glyph(c) {
            used.entry_or_default(g).push(c);
        }
    }
    for g in 0..face.num_glyphs().min(256) {
        let g = GlyphId(g);
        let _ = face.advance(g);
        let _ = face.lsb(g);
        let _ = face.bbox(g);
        let _ = face.kern(g, GlyphId(g.0 ^ 1));
        let _ = face.gsub_single(*b"fina", g);
        let _ = face.gsub_ligature(*b"rlig", &[g, GlyphId(g.0 ^ 1)]);
        let _ = face.outline(g, &mut Null);
    }
    if let Ok(subset) = subset(&face, &used)
        && subset.format == SubsetFormat::TrueType
    {
        let Ok(sub) = Face::parse(&subset.bytes, &FontLimits::default()) else {
            panic!("a subset must parse again");
        };
        for g in 0..sub.num_glyphs() {
            let _ = sub.outline(GlyphId(g), &mut Null);
        }
        let _ = subset.w_array();
    }
    if let Ok(owned) = FaceData::new(data.to_vec(), &LIMITS) {
        let mut stack = FontStack::new();
        stack.push(std::sync::Arc::new(owned));
        let _ = shape(TEXT, &stack, Direction::Rtl);
    }
});

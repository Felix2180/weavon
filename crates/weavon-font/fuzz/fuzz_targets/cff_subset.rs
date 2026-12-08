#![no_main]
//! Changes bytes of the CFF test fonts and subsets them. Each subset must
//! finish without a panic and in bounded time.
//!
//! The first input byte selects a test font. Each following group of three
//! bytes writes one byte: a 16-bit position in the font file, and the new
//! value. Most changes then fall in the `CFF ` or `CFF2` table, the largest
//! table of each font, so the fuzzer reaches the charstring and DICT code
//! with a valid font around it.

use libfuzzer_sys::fuzz_target;
use weavon_font::{Collection, Face, FontLimits, GlyphSet, subset};

static FONTS: [&[u8]; 4] = [
    include_bytes!("../../../../conformance/fixtures/fonts/weavon-test-cjk.otf"),
    include_bytes!("../../../../conformance/fixtures/fonts/weavon-test-cjk-vf.otf"),
    include_bytes!("../../../../conformance/fixtures/fonts/weavon-test-serif.otf"),
    include_bytes!("../../../../conformance/fixtures/fonts/weavon-test.otc"),
];

const TEXT: &str = "中文日本語한국어テストひらがな你好世界。A quick brown fox. ÀÉ ﬁ";

fuzz_target!(|data: &[u8]| {
    let Some((&which, patches)) = data.split_first() else {
        return;
    };
    let mut font = FONTS[usize::from(which) % FONTS.len()].to_vec();
    for p in patches.chunks_exact(3) {
        let at = usize::from(u16::from_be_bytes([p[0], p[1]])) % font.len();
        font[at] = p[2];
    }
    let limits = FontLimits::default();
    let faces: Vec<Face<'_>> = match Collection::parse(&font, &limits) {
        Ok(c) => (0..c.len()).filter_map(|i| c.face(i).ok()).collect(),
        Err(_) => Face::parse(&font, &limits).into_iter().collect(),
    };
    for face in faces {
        let mut used = GlyphSet::new();
        for c in TEXT.chars() {
            if let Some(g) = face.glyph(c) {
                used.entry_or_default(g).push(c);
            }
        }
        let _ = subset(&face, &used);
    }
});

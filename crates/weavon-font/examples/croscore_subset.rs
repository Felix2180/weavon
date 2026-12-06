//! Writes the Croscore core font subsets that `weavon-data` embeds.
//!
//! Usage:
//!
//! ```text
//! cargo run -p weavon-font --example croscore_subset -- SRC_DIR OUT_DIR
//! ```
//!
//! `SRC_DIR` holds `Arimo-Regular.ttf`, `Arimo-Bold.ttf` and
//! `Cousine-Regular.ttf`. The subsets keep WGL4, Greek, Hebrew and common
//! math symbols, without hinting.

use std::path::PathBuf;
use std::process::ExitCode;

use weavon_font::{Face, FontLimits, GlyphSet, subset_truetype};

/// The Windows Glyph List 4 (WGL4) character ranges.
const WGL4: &[(u32, u32)] = &[
    (0x0020, 0x007E),
    (0x00A0, 0x017F),
    (0x0192, 0x0192),
    (0x01FA, 0x01FF),
    (0x02C6, 0x02C7),
    (0x02C9, 0x02C9),
    (0x02D8, 0x02DD),
    (0x0384, 0x038A),
    (0x038C, 0x038C),
    (0x038E, 0x03A1),
    (0x03A3, 0x03CE),
    (0x0401, 0x040C),
    (0x040E, 0x044F),
    (0x0451, 0x045C),
    (0x045E, 0x045F),
    (0x0490, 0x0491),
    (0x1E80, 0x1E85),
    (0x1EF2, 0x1EF3),
    (0x2013, 0x2015),
    (0x2017, 0x201E),
    (0x2020, 0x2022),
    (0x2026, 0x2026),
    (0x2030, 0x2030),
    (0x2032, 0x2033),
    (0x2039, 0x203A),
    (0x203C, 0x203C),
    (0x203E, 0x203E),
    (0x2044, 0x2044),
    (0x207F, 0x207F),
    (0x20A3, 0x20A4),
    (0x20A7, 0x20A7),
    (0x20AC, 0x20AC),
    (0x2105, 0x2105),
    (0x2113, 0x2113),
    (0x2116, 0x2116),
    (0x2122, 0x2122),
    (0x2126, 0x2126),
    (0x212E, 0x212E),
    (0x215B, 0x215E),
    (0x2190, 0x2195),
    (0x21A8, 0x21A8),
    (0x2202, 0x2202),
    (0x2206, 0x2206),
    (0x220F, 0x220F),
    (0x2211, 0x2212),
    (0x2215, 0x2215),
    (0x2219, 0x221A),
    (0x221E, 0x221F),
    (0x2229, 0x2229),
    (0x222B, 0x222B),
    (0x2248, 0x2248),
    (0x2260, 0x2261),
    (0x2264, 0x2265),
    (0x2302, 0x2302),
    (0x2310, 0x2310),
    (0x2320, 0x2321),
    (0x2500, 0x2500),
    (0x2502, 0x2502),
    (0x250C, 0x250C),
    (0x2510, 0x2510),
    (0x2514, 0x2514),
    (0x2518, 0x2518),
    (0x251C, 0x251C),
    (0x2524, 0x2524),
    (0x252C, 0x252C),
    (0x2534, 0x2534),
    (0x253C, 0x253C),
    (0x2550, 0x256C),
    (0x2580, 0x2580),
    (0x2584, 0x2584),
    (0x2588, 0x2588),
    (0x258C, 0x258C),
    (0x2590, 0x2593),
    (0x25A0, 0x25A1),
    (0x25AA, 0x25AC),
    (0x25B2, 0x25B2),
    (0x25BA, 0x25BA),
    (0x25BC, 0x25BC),
    (0x25C4, 0x25C4),
    (0x25CA, 0x25CB),
    (0x25CF, 0x25CF),
    (0x25D8, 0x25D9),
    (0x25E6, 0x25E6),
    (0x263A, 0x263C),
    (0x2640, 0x2640),
    (0x2642, 0x2642),
    (0x2660, 0x2660),
    (0x2663, 0x2663),
    (0x2665, 0x2666),
    (0x266A, 0x266B),
    (0xFB01, 0xFB02),
];

/// Greek, Hebrew, Vietnamese, Romanian, and common punctuation beyond WGL4,
/// included in all three bundled faces.
const EXTRA_RANGES: &[(u32, u32)] = &[
    (0x01A0, 0x01A1),
    (0x01AF, 0x01B0),
    (0x0218, 0x021B),
    (0x0370, 0x03FF),
    (0x0590, 0x05FF),
    (0x1EA0, 0x1EF9),
    (0x2000, 0x2012),
    (0x20AB, 0x20AB),
];

/// Full Latin Extended Additional and polytonic Greek Extended ranges kept in
/// Arimo Regular and Arimo Bold.
const PROPORTIONAL_EXTRA_RANGES: &[(u32, u32)] = &[(0x1E00, 0x1EFF), (0x1F00, 0x1FFF)];

/// Latin Extended-B, Combining Diacritical Marks, and full Cyrillic ranges kept
/// in Arimo Regular, which also serves as fallback for Bold and Mono.
const REGULAR_EXTRA_RANGES: &[(u32, u32)] = &[(0x0180, 0x024F), (0x0300, 0x036F), (0x0400, 0x052F)];

/// Common math symbols.
const MATH: &str = "∂∆∏∑−√∞∫≈≠≤≥±×÷·°′″→←↔⇒⇔∀∃∈∉∅⊂⊃⊆⊇∪∩∧∨¬⊕⊗⊥∥∝≪≫≡∼≃≅‖…";

/// Returns all characters of a subset with the given extra ranges.
fn charset(extra: &[&[(u32, u32)]]) -> Vec<char> {
    let mut out: Vec<char> = WGL4
        .iter()
        .chain(EXTRA_RANGES)
        .chain(extra.iter().flat_map(|ranges| ranges.iter()))
        .flat_map(|&(lo, hi)| (lo..=hi).filter_map(char::from_u32))
        .chain(MATH.chars())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let (Some(src), Some(out)) = (args.next(), args.next()) else {
        return Err("usage: croscore_subset SRC_DIR OUT_DIR".into());
    };
    let (src, out) = (PathBuf::from(src), PathBuf::from(out));
    let regular_chars = charset(&[PROPORTIONAL_EXTRA_RANGES, REGULAR_EXTRA_RANGES]);
    let bold_chars = charset(&[PROPORTIONAL_EXTRA_RANGES]);
    let mono_chars = charset(&[]);
    for (input, output, chars) in [
        ("Arimo-Regular.ttf", "arimo-regular.ttf", &regular_chars),
        ("Arimo-Bold.ttf", "arimo-bold.ttf", &bold_chars),
        ("Cousine-Regular.ttf", "cousine-regular.ttf", &mono_chars),
    ] {
        let data = std::fs::read(src.join(input)).map_err(|e| format!("{input}: {e}"))?;
        let face =
            Face::parse(&data, &FontLimits::default()).map_err(|e| format!("{input}: {e}"))?;
        let mut used = GlyphSet::new();
        for &c in chars {
            if let Some(g) = face.glyph(c) {
                used.entry_or_default(g).push(c);
            }
        }
        let subset = subset_truetype(&face, &used).map_err(|e| format!("{input}: {e}"))?;
        std::fs::write(out.join(output), &subset.bytes).map_err(|e| format!("{output}: {e}"))?;
        println!(
            "{output}: {} glyphs, {} bytes (source {} bytes)",
            subset.gid_map.len(),
            subset.bytes.len(),
            data.len()
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

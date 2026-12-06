//! Full Unicode case folding pinned to the Unicode Character Database 16.0.0,
//! matching Haskell `Data.Text.toCaseFold` used by Pandoc `Format` equality.
//!
//! All non-ASCII code points are resolved directly from the embedded Unicode
//! 16.0.0 tables rather than delegating to `char::to_lowercase()`, keeping
//! case folding deterministic across Rust standard library upgrades.

use std::str::Chars;

/// Returns `true` when `a` and `b` have the same full Unicode 16.0.0 case fold.
/// Each character folds independently, matching `Data.Text.toCaseFold`.
pub(crate) fn eq_case_fold(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(fold_char)
        .eq(b.chars().flat_map(fold_char))
}

/// Hashes `s` by its full Unicode 16.0.0 case fold so equal [`crate::Format`]
/// values produce the same hash stream.
pub(crate) fn hash_case_fold<H: std::hash::Hasher>(s: &str, state: &mut H) {
    if s.is_ascii() {
        for b in s.bytes() {
            state.write_u8(b.to_ascii_lowercase());
        }
    } else {
        let mut buf = [0u8; 4];
        for ch in s.chars().flat_map(fold_char) {
            for &byte in ch.encode_utf8(&mut buf).as_bytes() {
                state.write_u8(byte);
            }
        }
    }
    state.write_u8(0xFF);
}

enum FoldedChar {
    One(Option<char>),
    Str(Chars<'static>),
}

impl Iterator for FoldedChar {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        match self {
            FoldedChar::One(ch) => ch.take(),
            FoldedChar::Str(chars) => chars.next(),
        }
    }
}

/// A packed contiguous or alternating-pair run of single-character folds.
///
/// `packed` stores `start` in bits `0..21`, `count` (`1..=127`) in bits `21..28`,
/// and `step == 2` in bit `28`. `delta` is the signed scalar offset added to
/// each matching code point.
#[derive(Clone, Copy)]
struct FoldRun {
    packed: u32,
    delta: i32,
}

impl FoldRun {
    const fn new(start: u32, count: u8, step: u8, delta: i32) -> Self {
        let step_bit = if step == 2 { 1u32 << 28 } else { 0 };
        Self {
            packed: start | ((count as u32) << 21) | step_bit,
            delta,
        }
    }

    const fn start(self) -> u32 {
        self.packed & 0x1F_FFFF
    }

    const fn count(self) -> u32 {
        (self.packed >> 21) & 0x7F
    }

    const fn step(self) -> u32 {
        if (self.packed & (1u32 << 28)) != 0 {
            2
        } else {
            1
        }
    }
}

fn fold_char(c: char) -> FoldedChar {
    if c.is_ascii() {
        return FoldedChar::One(Some(c.to_ascii_lowercase()));
    }
    let code = u32::from(c);
    let idx = SINGLE_RUNS.partition_point(|r| r.start() <= code);
    if idx > 0 {
        let run = SINGLE_RUNS[idx - 1];
        let offset = code - run.start();
        let step = run.step();
        if offset.is_multiple_of(step) && offset / step < run.count() {
            let mapped = code.wrapping_add_signed(run.delta);
            return FoldedChar::One(Some(char::from_u32(mapped).unwrap_or(c)));
        }
    }
    if let Ok(i) = MULTI_FOLDS.binary_search_by_key(&code, |&(cp, _)| cp) {
        return FoldedChar::Str(multi_text(MULTI_FOLDS[i].1).chars());
    }
    FoldedChar::One(Some(c))
}

/// A string span of `MULTI_TEXT`: its start and end byte offsets.
type Span = (u16, u16);

fn multi_text((start, end): Span) -> &'static str {
    MULTI_TEXT
        .get(usize::from(start)..usize::from(end))
        .unwrap_or_default()
}

/// Compressed single-character non-ASCII full case folds in Unicode 16.0.0 (1427 code points in 199 runs).
static SINGLE_RUNS: [FoldRun; 199] = [
    FoldRun::new(0x00B5, 1, 1, 775),
    FoldRun::new(0x00C0, 23, 1, 32),
    FoldRun::new(0x00D8, 7, 1, 32),
    FoldRun::new(0x0100, 24, 2, 1),
    FoldRun::new(0x0132, 3, 2, 1),
    FoldRun::new(0x0139, 8, 2, 1),
    FoldRun::new(0x014A, 23, 2, 1),
    FoldRun::new(0x0178, 1, 1, -121),
    FoldRun::new(0x0179, 3, 2, 1),
    FoldRun::new(0x017F, 1, 1, -268),
    FoldRun::new(0x0181, 1, 1, 210),
    FoldRun::new(0x0182, 2, 2, 1),
    FoldRun::new(0x0186, 1, 1, 206),
    FoldRun::new(0x0187, 1, 1, 1),
    FoldRun::new(0x0189, 2, 1, 205),
    FoldRun::new(0x018B, 1, 1, 1),
    FoldRun::new(0x018E, 1, 1, 79),
    FoldRun::new(0x018F, 1, 1, 202),
    FoldRun::new(0x0190, 1, 1, 203),
    FoldRun::new(0x0191, 1, 1, 1),
    FoldRun::new(0x0193, 1, 1, 205),
    FoldRun::new(0x0194, 1, 1, 207),
    FoldRun::new(0x0196, 1, 1, 211),
    FoldRun::new(0x0197, 1, 1, 209),
    FoldRun::new(0x0198, 1, 1, 1),
    FoldRun::new(0x019C, 1, 1, 211),
    FoldRun::new(0x019D, 1, 1, 213),
    FoldRun::new(0x019F, 1, 1, 214),
    FoldRun::new(0x01A0, 3, 2, 1),
    FoldRun::new(0x01A6, 1, 1, 218),
    FoldRun::new(0x01A7, 1, 1, 1),
    FoldRun::new(0x01A9, 1, 1, 218),
    FoldRun::new(0x01AC, 1, 1, 1),
    FoldRun::new(0x01AE, 1, 1, 218),
    FoldRun::new(0x01AF, 1, 1, 1),
    FoldRun::new(0x01B1, 2, 1, 217),
    FoldRun::new(0x01B3, 2, 2, 1),
    FoldRun::new(0x01B7, 1, 1, 219),
    FoldRun::new(0x01B8, 1, 1, 1),
    FoldRun::new(0x01BC, 1, 1, 1),
    FoldRun::new(0x01C4, 1, 1, 2),
    FoldRun::new(0x01C5, 1, 1, 1),
    FoldRun::new(0x01C7, 1, 1, 2),
    FoldRun::new(0x01C8, 1, 1, 1),
    FoldRun::new(0x01CA, 1, 1, 2),
    FoldRun::new(0x01CB, 9, 2, 1),
    FoldRun::new(0x01DE, 9, 2, 1),
    FoldRun::new(0x01F1, 1, 1, 2),
    FoldRun::new(0x01F2, 2, 2, 1),
    FoldRun::new(0x01F6, 1, 1, -97),
    FoldRun::new(0x01F7, 1, 1, -56),
    FoldRun::new(0x01F8, 20, 2, 1),
    FoldRun::new(0x0220, 1, 1, -130),
    FoldRun::new(0x0222, 9, 2, 1),
    FoldRun::new(0x023A, 1, 1, 10795),
    FoldRun::new(0x023B, 1, 1, 1),
    FoldRun::new(0x023D, 1, 1, -163),
    FoldRun::new(0x023E, 1, 1, 10792),
    FoldRun::new(0x0241, 1, 1, 1),
    FoldRun::new(0x0243, 1, 1, -195),
    FoldRun::new(0x0244, 1, 1, 69),
    FoldRun::new(0x0245, 1, 1, 71),
    FoldRun::new(0x0246, 5, 2, 1),
    FoldRun::new(0x0345, 1, 1, 116),
    FoldRun::new(0x0370, 2, 2, 1),
    FoldRun::new(0x0376, 1, 1, 1),
    FoldRun::new(0x037F, 1, 1, 116),
    FoldRun::new(0x0386, 1, 1, 38),
    FoldRun::new(0x0388, 3, 1, 37),
    FoldRun::new(0x038C, 1, 1, 64),
    FoldRun::new(0x038E, 2, 1, 63),
    FoldRun::new(0x0391, 17, 1, 32),
    FoldRun::new(0x03A3, 9, 1, 32),
    FoldRun::new(0x03C2, 1, 1, 1),
    FoldRun::new(0x03CF, 1, 1, 8),
    FoldRun::new(0x03D0, 1, 1, -30),
    FoldRun::new(0x03D1, 1, 1, -25),
    FoldRun::new(0x03D5, 1, 1, -15),
    FoldRun::new(0x03D6, 1, 1, -22),
    FoldRun::new(0x03D8, 12, 2, 1),
    FoldRun::new(0x03F0, 1, 1, -54),
    FoldRun::new(0x03F1, 1, 1, -48),
    FoldRun::new(0x03F4, 1, 1, -60),
    FoldRun::new(0x03F5, 1, 1, -64),
    FoldRun::new(0x03F7, 1, 1, 1),
    FoldRun::new(0x03F9, 1, 1, -7),
    FoldRun::new(0x03FA, 1, 1, 1),
    FoldRun::new(0x03FD, 3, 1, -130),
    FoldRun::new(0x0400, 16, 1, 80),
    FoldRun::new(0x0410, 32, 1, 32),
    FoldRun::new(0x0460, 17, 2, 1),
    FoldRun::new(0x048A, 27, 2, 1),
    FoldRun::new(0x04C0, 1, 1, 15),
    FoldRun::new(0x04C1, 7, 2, 1),
    FoldRun::new(0x04D0, 48, 2, 1),
    FoldRun::new(0x0531, 38, 1, 48),
    FoldRun::new(0x10A0, 38, 1, 7264),
    FoldRun::new(0x10C7, 1, 1, 7264),
    FoldRun::new(0x10CD, 1, 1, 7264),
    FoldRun::new(0x13F8, 6, 1, -8),
    FoldRun::new(0x1C80, 1, 1, -6222),
    FoldRun::new(0x1C81, 1, 1, -6221),
    FoldRun::new(0x1C82, 1, 1, -6212),
    FoldRun::new(0x1C83, 2, 1, -6210),
    FoldRun::new(0x1C85, 1, 1, -6211),
    FoldRun::new(0x1C86, 1, 1, -6204),
    FoldRun::new(0x1C87, 1, 1, -6180),
    FoldRun::new(0x1C88, 1, 1, 35267),
    FoldRun::new(0x1C89, 1, 1, 1),
    FoldRun::new(0x1C90, 43, 1, -3008),
    FoldRun::new(0x1CBD, 3, 1, -3008),
    FoldRun::new(0x1E00, 75, 2, 1),
    FoldRun::new(0x1E9B, 1, 1, -58),
    FoldRun::new(0x1EA0, 48, 2, 1),
    FoldRun::new(0x1F08, 8, 1, -8),
    FoldRun::new(0x1F18, 6, 1, -8),
    FoldRun::new(0x1F28, 8, 1, -8),
    FoldRun::new(0x1F38, 8, 1, -8),
    FoldRun::new(0x1F48, 6, 1, -8),
    FoldRun::new(0x1F59, 4, 2, -8),
    FoldRun::new(0x1F68, 8, 1, -8),
    FoldRun::new(0x1FB8, 2, 1, -8),
    FoldRun::new(0x1FBA, 2, 1, -74),
    FoldRun::new(0x1FBE, 1, 1, -7173),
    FoldRun::new(0x1FC8, 4, 1, -86),
    FoldRun::new(0x1FD8, 2, 1, -8),
    FoldRun::new(0x1FDA, 2, 1, -100),
    FoldRun::new(0x1FE8, 2, 1, -8),
    FoldRun::new(0x1FEA, 2, 1, -112),
    FoldRun::new(0x1FEC, 1, 1, -7),
    FoldRun::new(0x1FF8, 2, 1, -128),
    FoldRun::new(0x1FFA, 2, 1, -126),
    FoldRun::new(0x2126, 1, 1, -7517),
    FoldRun::new(0x212A, 1, 1, -8383),
    FoldRun::new(0x212B, 1, 1, -8262),
    FoldRun::new(0x2132, 1, 1, 28),
    FoldRun::new(0x2160, 16, 1, 16),
    FoldRun::new(0x2183, 1, 1, 1),
    FoldRun::new(0x24B6, 26, 1, 26),
    FoldRun::new(0x2C00, 48, 1, 48),
    FoldRun::new(0x2C60, 1, 1, 1),
    FoldRun::new(0x2C62, 1, 1, -10743),
    FoldRun::new(0x2C63, 1, 1, -3814),
    FoldRun::new(0x2C64, 1, 1, -10727),
    FoldRun::new(0x2C67, 3, 2, 1),
    FoldRun::new(0x2C6D, 1, 1, -10780),
    FoldRun::new(0x2C6E, 1, 1, -10749),
    FoldRun::new(0x2C6F, 1, 1, -10783),
    FoldRun::new(0x2C70, 1, 1, -10782),
    FoldRun::new(0x2C72, 1, 1, 1),
    FoldRun::new(0x2C75, 1, 1, 1),
    FoldRun::new(0x2C7E, 2, 1, -10815),
    FoldRun::new(0x2C80, 50, 2, 1),
    FoldRun::new(0x2CEB, 2, 2, 1),
    FoldRun::new(0x2CF2, 1, 1, 1),
    FoldRun::new(0xA640, 23, 2, 1),
    FoldRun::new(0xA680, 14, 2, 1),
    FoldRun::new(0xA722, 7, 2, 1),
    FoldRun::new(0xA732, 31, 2, 1),
    FoldRun::new(0xA779, 2, 2, 1),
    FoldRun::new(0xA77D, 1, 1, -35332),
    FoldRun::new(0xA77E, 5, 2, 1),
    FoldRun::new(0xA78B, 1, 1, 1),
    FoldRun::new(0xA78D, 1, 1, -42280),
    FoldRun::new(0xA790, 2, 2, 1),
    FoldRun::new(0xA796, 10, 2, 1),
    FoldRun::new(0xA7AA, 1, 1, -42308),
    FoldRun::new(0xA7AB, 1, 1, -42319),
    FoldRun::new(0xA7AC, 1, 1, -42315),
    FoldRun::new(0xA7AD, 1, 1, -42305),
    FoldRun::new(0xA7AE, 1, 1, -42308),
    FoldRun::new(0xA7B0, 1, 1, -42258),
    FoldRun::new(0xA7B1, 1, 1, -42282),
    FoldRun::new(0xA7B2, 1, 1, -42261),
    FoldRun::new(0xA7B3, 1, 1, 928),
    FoldRun::new(0xA7B4, 8, 2, 1),
    FoldRun::new(0xA7C4, 1, 1, -48),
    FoldRun::new(0xA7C5, 1, 1, -42307),
    FoldRun::new(0xA7C6, 1, 1, -35384),
    FoldRun::new(0xA7C7, 2, 2, 1),
    FoldRun::new(0xA7CB, 1, 1, -42343),
    FoldRun::new(0xA7CC, 1, 1, 1),
    FoldRun::new(0xA7D0, 1, 1, 1),
    FoldRun::new(0xA7D6, 3, 2, 1),
    FoldRun::new(0xA7DC, 1, 1, -42561),
    FoldRun::new(0xA7F5, 1, 1, 1),
    FoldRun::new(0xAB70, 80, 1, -38864),
    FoldRun::new(0xFF21, 26, 1, 32),
    FoldRun::new(0x10400, 40, 1, 40),
    FoldRun::new(0x104B0, 36, 1, 40),
    FoldRun::new(0x10570, 11, 1, 39),
    FoldRun::new(0x1057C, 15, 1, 39),
    FoldRun::new(0x1058C, 7, 1, 39),
    FoldRun::new(0x10594, 2, 1, 39),
    FoldRun::new(0x10C80, 51, 1, 64),
    FoldRun::new(0x10D50, 22, 1, 32),
    FoldRun::new(0x118A0, 32, 1, 32),
    FoldRun::new(0x16E40, 32, 1, 32),
    FoldRun::new(0x1E900, 34, 1, 34),
];

/// The target text of `MULTI_FOLDS`.
const MULTI_TEXT: &str = concat!(
    "ffiffl\u{3B1}\u{342}\u{3B9}\u{3B7}\u{342}\u{3B9}\u{3B9}\u{308}\u{300}\u{3B9}\u{308}",
    "\u{301}\u{3B9}\u{308}\u{342}\u{3C5}\u{308}\u{300}\u{3C5}\u{308}\u{301}\u{3C5}\u{308}",
    "\u{342}\u{3C5}\u{313}\u{300}\u{3C5}\u{313}\u{301}\u{3C5}\u{313}\u{342}\u{3C9}\u{342}",
    "\u{3B9}a\u{2BE}h\u{331}i\u{307}j\u{30C}ssstt\u{308}w\u{30A}y\u{30A}\u{2BC}n\u{3AC}",
    "\u{3B9}\u{3AE}\u{3B9}\u{3B1}\u{3B9}\u{3B7}\u{3B9}\u{3B9}\u{342}\u{3C1}\u{313}\u{3C5}",
    "\u{342}\u{3C9}\u{3B9}\u{3CE}\u{3B9}\u{565}\u{582}\u{574}\u{565}\u{574}\u{56B}\u{574}",
    "\u{56D}\u{574}\u{576}\u{57E}\u{576}\u{1F00}\u{3B9}\u{1F01}\u{3B9}\u{1F02}\u{3B9}",
    "\u{1F03}\u{3B9}\u{1F04}\u{3B9}\u{1F05}\u{3B9}\u{1F06}\u{3B9}\u{1F07}\u{3B9}\u{1F20}",
    "\u{3B9}\u{1F21}\u{3B9}\u{1F22}\u{3B9}\u{1F23}\u{3B9}\u{1F24}\u{3B9}\u{1F25}\u{3B9}",
    "\u{1F26}\u{3B9}\u{1F27}\u{3B9}\u{1F60}\u{3B9}\u{1F61}\u{3B9}\u{1F62}\u{3B9}\u{1F63}",
    "\u{3B9}\u{1F64}\u{3B9}\u{1F65}\u{3B9}\u{1F66}\u{3B9}\u{1F67}\u{3B9}\u{1F70}\u{3B9}",
    "\u{1F74}\u{3B9}\u{1F7C}\u{3B9}",
);

/// Multi-character full case folds in Unicode 16.0.0 (104 code points).
static MULTI_FOLDS: [(u32, Span); 104] = [
    (0x00DF, (90, 92)),
    (0x0130, (84, 87)),
    (0x0149, (103, 106)),
    (0x01F0, (87, 90)),
    (0x0390, (24, 30)),
    (0x03B0, (42, 48)),
    (0x0587, (142, 146)),
    (0x1E96, (81, 84)),
    (0x1E97, (94, 97)),
    (0x1E98, (97, 100)),
    (0x1E99, (100, 103)),
    (0x1E9A, (78, 81)),
    (0x1E9E, (90, 92)),
    (0x1F50, (54, 58)),
    (0x1F52, (54, 60)),
    (0x1F54, (60, 66)),
    (0x1F56, (66, 72)),
    (0x1F80, (166, 171)),
    (0x1F81, (171, 176)),
    (0x1F82, (176, 181)),
    (0x1F83, (181, 186)),
    (0x1F84, (186, 191)),
    (0x1F85, (191, 196)),
    (0x1F86, (196, 201)),
    (0x1F87, (201, 206)),
    (0x1F88, (166, 171)),
    (0x1F89, (171, 176)),
    (0x1F8A, (176, 181)),
    (0x1F8B, (181, 186)),
    (0x1F8C, (186, 191)),
    (0x1F8D, (191, 196)),
    (0x1F8E, (196, 201)),
    (0x1F8F, (201, 206)),
    (0x1F90, (206, 211)),
    (0x1F91, (211, 216)),
    (0x1F92, (216, 221)),
    (0x1F93, (221, 226)),
    (0x1F94, (226, 231)),
    (0x1F95, (231, 236)),
    (0x1F96, (236, 241)),
    (0x1F97, (241, 246)),
    (0x1F98, (206, 211)),
    (0x1F99, (211, 216)),
    (0x1F9A, (216, 221)),
    (0x1F9B, (221, 226)),
    (0x1F9C, (226, 231)),
    (0x1F9D, (231, 236)),
    (0x1F9E, (236, 241)),
    (0x1F9F, (241, 246)),
    (0x1FA0, (246, 251)),
    (0x1FA1, (251, 256)),
    (0x1FA2, (256, 261)),
    (0x1FA3, (261, 266)),
    (0x1FA4, (266, 271)),
    (0x1FA5, (271, 276)),
    (0x1FA6, (276, 281)),
    (0x1FA7, (281, 286)),
    (0x1FA8, (246, 251)),
    (0x1FA9, (251, 256)),
    (0x1FAA, (256, 261)),
    (0x1FAB, (261, 266)),
    (0x1FAC, (266, 271)),
    (0x1FAD, (271, 276)),
    (0x1FAE, (276, 281)),
    (0x1FAF, (281, 286)),
    (0x1FB2, (286, 291)),
    (0x1FB3, (114, 118)),
    (0x1FB4, (106, 110)),
    (0x1FB6, (6, 10)),
    (0x1FB7, (6, 12)),
    (0x1FBC, (114, 118)),
    (0x1FC2, (291, 296)),
    (0x1FC3, (118, 122)),
    (0x1FC4, (110, 114)),
    (0x1FC6, (12, 16)),
    (0x1FC7, (12, 18)),
    (0x1FCC, (118, 122)),
    (0x1FD2, (18, 24)),
    (0x1FD3, (24, 30)),
    (0x1FD6, (122, 126)),
    (0x1FD7, (30, 36)),
    (0x1FE2, (36, 42)),
    (0x1FE3, (42, 48)),
    (0x1FE4, (126, 130)),
    (0x1FE6, (130, 134)),
    (0x1FE7, (48, 54)),
    (0x1FF2, (296, 301)),
    (0x1FF3, (134, 138)),
    (0x1FF4, (138, 142)),
    (0x1FF6, (72, 76)),
    (0x1FF7, (72, 78)),
    (0x1FFC, (134, 138)),
    (0xFB00, (0, 2)),
    (0xFB01, (1, 3)),
    (0xFB02, (4, 6)),
    (0xFB03, (0, 3)),
    (0xFB04, (3, 6)),
    (0xFB05, (92, 94)),
    (0xFB06, (92, 94)),
    (0xFB13, (158, 162)),
    (0xFB14, (146, 150)),
    (0xFB15, (150, 154)),
    (0xFB16, (162, 166)),
    (0xFB17, (154, 158)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_16_0_0_full_case_folding_matches_fingerprint() {
        assert!(SINGLE_RUNS.windows(2).all(|pair| pair[0].start()
            + (pair[0].count() - 1) * pair[0].step()
            < pair[1].start()));
        assert!(MULTI_FOLDS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        let mut changed: usize = 0;
        let mut buf = String::new();
        for code in 0u32..=0x10_FFFF {
            let Some(ch) = char::from_u32(code) else {
                continue;
            };
            buf.clear();
            buf.extend(fold_char(ch));
            if buf.len() == ch.len_utf8() && buf.starts_with(ch) {
                continue;
            }
            changed += 1;
            for byte in code.to_le_bytes().into_iter().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            for byte in buf.bytes().chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(changed, 1557);
        assert_eq!(fp, 0xc5ded601be9a200e);
    }

    #[test]
    fn unicode_16_0_0_spot_checks_and_version_pinning() {
        assert!(eq_case_fold("AΣ", "aς"));
        assert!(eq_case_fold("AΣ", "aσ"));
        assert!(eq_case_fold("STRASSE", "straße"));
        assert!(eq_case_fold("ſ", "s"));
        assert!(eq_case_fold("\u{13A0}", "\u{AB70}"));
        // Unicode 17.0.0 added folding for U+A7CE -> U+A7CF, which Unicode 16.0.0 leaves distinct.
        assert!(!eq_case_fold("\u{A7CE}", "\u{A7CF}"));
    }
}

//! The standard Type 1 fonts, the WinAnsi encoding and the glyph widths.
//!
//! Each PDF viewer has the 14 standard fonts, so the engine embeds no font
//! data. The widths are the advance widths of the standard font metrics, in
//! units of 1/1000 of the font size.

/// One of the six standard fonts of the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Font {
    Regular,
    Bold,
    Oblique,
    BoldOblique,
    Mono,
    MonoBold,
}

impl Font {
    pub(super) const ALL: [Font; 6] = [
        Font::Regular,
        Font::Bold,
        Font::Oblique,
        Font::BoldOblique,
        Font::Mono,
        Font::MonoBold,
    ];

    /// Selects the font for a style. Courier has no oblique face here.
    pub(super) fn pick(bold: bool, italic: bool, mono: bool) -> Font {
        match (mono, bold, italic) {
            (true, false, _) => Font::Mono,
            (true, true, _) => Font::MonoBold,
            (false, false, false) => Font::Regular,
            (false, true, false) => Font::Bold,
            (false, false, true) => Font::Oblique,
            (false, true, true) => Font::BoldOblique,
        }
    }

    /// The resource name in the page resources.
    pub(super) fn resource(self) -> &'static str {
        match self {
            Font::Regular => "F1",
            Font::Bold => "F2",
            Font::Oblique => "F3",
            Font::BoldOblique => "F4",
            Font::Mono => "F5",
            Font::MonoBold => "F6",
        }
    }

    /// The PostScript name of the standard font.
    pub(super) fn base_font(self) -> &'static str {
        match self {
            Font::Regular => "Helvetica",
            Font::Bold => "Helvetica-Bold",
            Font::Oblique => "Helvetica-Oblique",
            Font::BoldOblique => "Helvetica-BoldOblique",
            Font::Mono => "Courier",
            Font::MonoBold => "Courier-Bold",
        }
    }

    /// The advance width of one WinAnsi byte, in 1/1000 of the font size.
    pub(crate) fn glyph_width(self, byte: u8) -> u16 {
        let bold = match self {
            Font::Mono | Font::MonoBold => return 600,
            Font::Regular | Font::Oblique => false,
            Font::Bold | Font::BoldOblique => true,
        };
        match byte {
            32..=126 => {
                let table = if bold { &HELVETICA_BOLD } else { &HELVETICA };
                table[usize::from(byte - 32)]
            }
            _ => high_width(byte, bold),
        }
    }

    /// The width of WinAnsi text at a font size, in points.
    pub(super) fn width(self, bytes: &[u8], size: f64) -> f64 {
        let units: u32 = bytes
            .iter()
            .map(|&byte| u32::from(self.glyph_width(byte)))
            .sum();
        f64::from(units) * size / 1000.0
    }
}

/// Helvetica widths for the bytes 32 to 126.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // ' '../
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 0..9
    278, 278, 584, 584, 584, 556, 1015, // :..@
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, // A..M
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, // N..Z
    278, 278, 278, 469, 556, 333, // [..`
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, // a..m
    556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, // n..z
    334, 260, 334, 584, // {..~
];

/// Helvetica-Bold widths for the bytes 32 to 126.
const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, // ' '../
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 0..9
    333, 333, 584, 584, 584, 611, 975, // :..@
    722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, // A..M
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, // N..Z
    333, 278, 333, 584, 556, 333, // [..`
    556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, // a..m
    611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, // n..z
    389, 280, 389, 584, // {..~
];

/// The base letter of each byte from 0xC0 to 0xFF, for the width of an
/// accented letter. `*` marks a byte with its own width.
const LATIN1_BASE: &[u8; 64] = b"AAAAAA*CEEEEIIIIDNOOOOO*OUUUUYP*aaaaaa*ceeeeiiiidnooooo*ouuuuypy";

fn high_width(byte: u8, bold: bool) -> u16 {
    let pick = |regular: u16, heavy: u16| if bold { heavy } else { regular };
    if byte >= 0xC0 {
        let base = LATIN1_BASE[usize::from(byte - 0xC0)];
        if base != b'*' {
            // Accented `i` letters use the dotless `i`, which is wider.
            if matches!(byte, 0xEC..=0xEF) {
                return 278;
            }
            return Font::Regular.glyph_width_ascii(base, bold);
        }
    }
    match byte {
        0x82 | 0x91 | 0x92 => pick(222, 278),
        0x84 | 0x93 | 0x94 => pick(333, 500),
        0x85 | 0x89 | 0x8C | 0x97 | 0x99 | 0xC6 => 1000,
        0x88 | 0x8B | 0x98 | 0x9B | 0xA1 | 0xA8 | 0xAD | 0xAF | 0xB2 | 0xB3 | 0xB4 | 0xB8
        | 0xB9 => 333,
        0x8A | 0x9F | 0xDE => 667,
        0x8E => 611,
        0x95 => 350,
        0x9A => pick(500, 556),
        0x9C => 944,
        0x9E => 500,
        0xA0 | 0xB7 => 278,
        0xA6 => pick(260, 280),
        0xA9 | 0xAE => 737,
        0xAA => 370,
        0xAC | 0xB1 | 0xD7 | 0xF7 => 584,
        0xB0 => 400,
        0xB5 => pick(556, 611),
        0xB6 => pick(537, 556),
        0xBA => 365,
        0xBC..=0xBE => 834,
        0xBF | 0xDF | 0xF8 => 611,
        0xE6 => 889,
        0xFE => pick(556, 611),
        _ => 556,
    }
}

impl Font {
    fn glyph_width_ascii(self, byte: u8, bold: bool) -> u16 {
        let table = if bold { &HELVETICA_BOLD } else { &HELVETICA };
        table[usize::from(byte.saturating_sub(32).min(94))]
    }
}

/// The WinAnsi bytes 0x80 to 0x9F and their Unicode characters.
const WIN_ANSI_HIGH: [(char, u8); 27] = [
    ('\u{20AC}', 0x80),
    ('\u{201A}', 0x82),
    ('\u{0192}', 0x83),
    ('\u{201E}', 0x84),
    ('\u{2026}', 0x85),
    ('\u{2020}', 0x86),
    ('\u{2021}', 0x87),
    ('\u{02C6}', 0x88),
    ('\u{2030}', 0x89),
    ('\u{0160}', 0x8A),
    ('\u{2039}', 0x8B),
    ('\u{0152}', 0x8C),
    ('\u{017D}', 0x8E),
    ('\u{2018}', 0x91),
    ('\u{2019}', 0x92),
    ('\u{201C}', 0x93),
    ('\u{201D}', 0x94),
    ('\u{2022}', 0x95),
    ('\u{2013}', 0x96),
    ('\u{2014}', 0x97),
    ('\u{02DC}', 0x98),
    ('\u{2122}', 0x99),
    ('\u{0161}', 0x9A),
    ('\u{203A}', 0x9B),
    ('\u{0153}', 0x9C),
    ('\u{017E}', 0x9E),
    ('\u{0178}', 0x9F),
];

/// The base letter of each character from U+0100 to U+017F.
const LATIN_EXTENDED_A: &[u8; 128] = b"AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIi??JjKkkLlLlLlLlLlNnNnNnnNnOoOoOo??RrRrRrSsSsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZzs";

const GREEK_UPPER: [&str; 25] = [
    "Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta", "Theta", "Iota", "Kappa",
    "Lambda", "Mu", "Nu", "Xi", "Omicron", "Pi", "Rho", "?", "Sigma", "Tau", "Upsilon", "Phi",
    "Chi", "Psi", "Omega",
];

const GREEK_LOWER: [&str; 25] = [
    "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    "lambda", "mu", "nu", "xi", "omicron", "pi", "rho", "sigma", "sigma", "tau", "upsilon", "phi",
    "chi", "psi", "omega",
];

/// Encodes text as WinAnsi bytes. A character with no WinAnsi glyph gets
/// a plain replacement, such as `->` for `→`, or `?`.
pub(super) fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        encode_char(c, &mut out);
    }
    out
}

fn encode_char(c: char, out: &mut Vec<u8>) {
    let code = u32::from(c);
    match code {
        0x20..=0x7E => out.push(code as u8),
        0x09 | 0x0A | 0x0D => out.push(b' '),
        0x00..=0x1F | 0x7F..=0x9F | 0xAD => {}
        0xA0..=0xFF => out.push(code as u8),
        _ => {
            if let Some(&(_, byte)) = WIN_ANSI_HIGH.iter().find(|(ch, _)| *ch == c) {
                out.push(byte);
            } else if let Some(text) = replacement(c) {
                for ch in text.chars() {
                    encode_char(ch, out);
                }
            } else {
                out.push(b'?');
            }
        }
    }
}

/// The replacement text for a character outside WinAnsi.
fn replacement(c: char) -> Option<&'static str> {
    let code = u32::from(c);
    match code {
        0x0132 => return Some("IJ"),
        0x0133 => return Some("ij"),
        0x0149 => return Some("'n"),
        0x0100..=0x017F => {
            let index = (code - 0x0100) as usize;
            let byte = LATIN_EXTENDED_A[index];
            return (byte != b'?').then(|| ascii_letter(byte));
        }
        0x0218 => return Some("S"),
        0x0219 => return Some("s"),
        0x021A => return Some("T"),
        0x021B => return Some("t"),
        0x0300..=0x036F | 0x200B..=0x200F | 0x2060 | 0xFEFF => return Some(""),
        0x2000..=0x200A | 0x202F | 0x205F | 0x3000 => return Some(" "),
        0x0391..=0x03A9 => return Some(GREEK_UPPER[(code - 0x0391) as usize]),
        0x03B1..=0x03C9 => return Some(GREEK_LOWER[(code - 0x03B1) as usize]),
        _ => {}
    }
    Some(match c {
        '\u{03D1}' => "theta",
        '\u{03D5}' => "phi",
        '\u{03F5}' => "epsilon",
        '\u{2010}' | '\u{2011}' | '\u{2043}' | '\u{2212}' => "-",
        '\u{2012}' => "\u{2013}",
        '\u{2015}' => "\u{2014}",
        '\u{2023}' | '\u{25CF}' | '\u{25E6}' | '\u{25AA}' | '\u{25A0}' => "\u{2022}",
        '\u{2027}' | '\u{22C5}' | '\u{2219}' => "\u{B7}",
        '\u{2032}' => "'",
        '\u{2033}' => "\"",
        '\u{201B}' => "\u{2018}",
        '\u{201F}' => "\u{201C}",
        '\u{2044}' | '\u{2215}' => "/",
        '\u{2264}' | '\u{21D0}' => "<=",
        '\u{2265}' => ">=",
        '\u{2260}' => "!=",
        '\u{2248}' | '\u{223C}' => "~",
        '\u{2261}' => "==",
        '\u{2192}' | '\u{27F6}' => "->",
        '\u{2190}' | '\u{27F5}' => "<-",
        '\u{2194}' => "<->",
        '\u{21D2}' | '\u{27F9}' => "=>",
        '\u{21D4}' | '\u{27FA}' => "<=>",
        '\u{2191}' => "^",
        '\u{2193}' => "v",
        '\u{2213}' => "-+",
        '\u{221E}' => "inf",
        '\u{221A}' => "sqrt",
        '\u{2211}' => "Sum",
        '\u{220F}' => "Prod",
        '\u{222B}' => "integral",
        '\u{2202}' => "d",
        '\u{2207}' => "nabla",
        '\u{2208}' => " in ",
        '\u{2209}' => " not in ",
        '\u{2200}' => "for all ",
        '\u{2203}' => "exists ",
        '\u{2205}' => "\u{D8}",
        '\u{2227}' => " and ",
        '\u{2228}' => " or ",
        '\u{2229}' => " cap ",
        '\u{222A}' => " cup ",
        '\u{2217}' | '\u{2605}' | '\u{2606}' => "*",
        '\u{2713}' | '\u{2714}' => "v",
        '\u{2717}' | '\u{2718}' => "x",
        '\u{2116}' => "No.",
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        _ => return None,
    })
}

fn ascii_letter(byte: u8) -> &'static str {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    LETTERS
        .find(char::from(byte))
        .map_or("?", |index| &LETTERS[index..=index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_typographic_characters_without_utf8_bytes() {
        let text = "\u{2014}\u{2013}\u{201C}\u{201D}\u{2018}\u{2019}\u{2026}\u{2022}\u{D7}\u{F7}\u{2264}\u{2265}\u{2260}\u{2192}\u{2190}\u{2194}\u{B1}\u{B0}\u{A9}\u{AE}\u{2122}\u{A7}\u{A0}\u{E9}\u{4E2D}";
        let bytes = encode(text);
        assert_eq!(
            bytes,
            [
                &[0x97, 0x96, 0x93, 0x94, 0x91, 0x92, 0x85, 0x95, 0xD7, 0xF7][..],
                b"<=>=!=-><-<->",
                &[0xB1, 0xB0, 0xA9, 0xAE, 0x99, 0xA7, 0xA0, 0xE9],
                b"?",
            ]
            .concat()
        );
    }

    #[test]
    fn replaces_latin_extended_and_greek_letters() {
        assert_eq!(
            encode("\u{141}\u{f3}d\u{17A} \u{3B1}\u{3A9} \u{301}"),
            [&b"L"[..], &[0xF3], b"dz alphaOmega "].concat()
        );
        assert_eq!(encode("x\u{301}"), b"x");
    }

    #[test]
    fn measures_helvetica_and_courier() {
        assert_eq!(Font::Regular.width(b"Hi", 1000.0), 944.0);
        assert_eq!(Font::Bold.width(b"Hi", 1000.0), 1000.0);
        assert_eq!(Font::Mono.width(b"Hi!", 10.0), 18.0);
        assert_eq!(Font::Regular.glyph_width(0xE9), 556);
        assert_eq!(Font::Regular.glyph_width(0x97), 1000);
    }
}

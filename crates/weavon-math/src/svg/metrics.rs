//! Estimated glyph metrics in em for a serif math font.
//!
//! The renderer does not read font files. Each glyph run is centred on its
//! estimated box, so an error in the estimate spreads to both sides.

use super::boxes::{Family, Font};

/// Font style of a positioned math glyph run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MathFont {
    /// Upright serif math text.
    #[default]
    Roman,
    /// Italic serif math text.
    Italic,
    /// Bold upright serif math text.
    Bold,
    /// Bold italic serif math text.
    BoldItalic,
    /// Sans-serif math text.
    Sans,
    /// Monospace math text.
    Mono,
    /// Script or calligraphic math text.
    Script,
    /// Fraktur math text.
    Fraktur,
    /// Double-struck (blackboard bold) math text.
    DoubleStruck,
}

impl MathFont {
    /// Maps a public [`MathFont`] to the internal [`Font`] used by heuristic metrics.
    pub(super) fn to_box_font(self) -> Font {
        match self {
            MathFont::Roman | MathFont::Script | MathFont::Fraktur | MathFont::DoubleStruck => {
                Font {
                    italic: false,
                    bold: false,
                    family: Family::Serif,
                }
            }
            MathFont::Italic => Font {
                italic: true,
                bold: false,
                family: Family::Serif,
            },
            MathFont::Bold => Font {
                italic: false,
                bold: true,
                family: Family::Serif,
            },
            MathFont::BoldItalic => Font {
                italic: true,
                bold: true,
                family: Family::Serif,
            },
            MathFont::Sans => Font {
                italic: false,
                bold: false,
                family: Family::Sans,
            },
            MathFont::Mono => Font {
                italic: false,
                bold: false,
                family: Family::Mono,
            },
        }
    }
}

/// Measured dimensions of a glyph run, in em units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlyphMetrics {
    /// Advance width of the run, in em units.
    pub width: f64,
    /// Extent above the baseline, in em units.
    pub ascent: f64,
    /// Extent below the baseline, in em units.
    pub descent: f64,
}

/// Pluggable glyph metric provider for TeX math layout.
///
/// Implementors return dimensions scaled to `size_em` (where `1.0` represents
/// the base formula font size).
pub trait MathMetrics {
    /// Measures `text` rendered in `font` at font size `size_em`, returning
    /// its advance width, ascent, and descent in em units.
    fn measure(&self, font: MathFont, text: &str, size_em: f64) -> GlyphMetrics;
}

/// Built-in heuristic serif math metrics that require no external font files.
#[derive(Clone, Copy, Debug, Default)]
pub struct EstimatedMetrics;

impl MathMetrics for EstimatedMetrics {
    fn measure(&self, font: MathFont, text: &str, size_em: f64) -> GlyphMetrics {
        let base = measure(text, font.to_box_font());
        GlyphMetrics {
            width: base.width * size_em,
            ascent: base.ascent * size_em,
            descent: base.descent * size_em,
        }
    }
}

/// The estimated box of a glyph run at font size 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Metrics {
    pub(super) width: f64,
    pub(super) ascent: f64,
    pub(super) descent: f64,
}

const LARGE_OPS: &[char] = &[
    '\u{220f}', '\u{2210}', '\u{2211}', '\u{22c0}', '\u{22c1}', '\u{22c2}', '\u{22c3}', '\u{2a00}',
    '\u{2a01}', '\u{2a02}', '\u{2a04}', '\u{2a06}',
];
const INTEGRALS: &[char] = &[
    '\u{222b}', '\u{222c}', '\u{222d}', '\u{222e}', '\u{222f}', '\u{2230}', '\u{2231}', '\u{2232}',
    '\u{2233}', '\u{2a0c}', '\u{2a0f}',
];

fn single(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

/// Reports whether `text` is an integral sign.
pub(super) fn is_integral(text: &str) -> bool {
    single(text).is_some_and(|c| INTEGRALS.contains(&c))
}

/// Reports whether `text` is a large operator that grows in display math.
pub(super) fn is_large_op(text: &str) -> bool {
    single(text).is_some_and(|c| LARGE_OPS.contains(&c) || INTEGRALS.contains(&c))
}

fn in_ranges(c: char, ranges: &[(char, char)]) -> bool {
    ranges
        .iter()
        .any(|&(start, end)| (start..=end).contains(&c))
}

const ZERO_WIDTH: &[(char, char)] = &[
    ('\u{300}', '\u{36f}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{20d0}', '\u{20ff}'),
    ('\u{fe00}', '\u{fe0f}'),
    ('\u{fe20}', '\u{fe2f}'),
];

const WIDE: &[(char, char)] = &[
    ('\u{1100}', '\u{115f}'),
    ('\u{2e80}', '\u{a4cf}'),
    ('\u{ac00}', '\u{d7a3}'),
    ('\u{f900}', '\u{faff}'),
    ('\u{fe30}', '\u{fe4f}'),
    ('\u{ff00}', '\u{ff60}'),
    ('\u{ffe0}', '\u{ffe6}'),
    ('\u{1f300}', '\u{1faff}'),
    ('\u{20000}', '\u{3fffd}'),
];

const OPERATORS: &[(char, char)] = &[
    ('\u{2200}', '\u{22ff}'),
    ('\u{2a00}', '\u{2aff}'),
    ('\u{27c0}', '\u{27ef}'),
    ('\u{2980}', '\u{29ff}'),
];

/// The advance width of `c` at font size 1.
fn width(c: char) -> f64 {
    let special = match c {
        ' ' | '\u{a0}' | '\u{2005}' | '\u{2008}' => Some(0.25),
        '\u{2000}' | '\u{2002}' | '\u{2007}' => Some(0.5),
        '\u{2001}' | '\u{2003}' => Some(1.0),
        '\u{2004}' => Some(0.333),
        '\u{2006}' => Some(0.167),
        '\u{2009}' => Some(0.2),
        '\u{205f}' => Some(0.222),
        '\u{200a}' => Some(0.1),
        'i' | 'j' | 'l' | '\u{131}' | '\u{237}' => Some(0.32),
        '!' | '\'' | '|' | '.' | ',' | ':' | ';' => Some(0.28),
        '\u{2032}' | '\u{2033}' | '\u{2034}' => Some(0.3 * f64::from(u32::from(c) - 0x2031)),
        'f' | 't' | 'r' | 'I' | 'J' => Some(0.36),
        'm' | 'w' => Some(0.75),
        'M' | 'W' => Some(0.92),
        '(' | ')' | '[' | ']' | '{' | '}' => Some(0.39),
        '/' | '\\' => Some(0.45),
        '+' | '-' | '=' | '<' | '>' | '\u{d7}' | '\u{f7}' | '\u{b1}' | '\u{2212}' | '\u{2213}' => {
            Some(0.78)
        }
        '\u{b7}' | '\u{22c5}' | '\u{2219}' => Some(0.28),
        '\u{2016}' | '\u{2225}' => Some(0.45),
        '\u{2308}'..='\u{230b}' | '\u{27e8}' | '\u{27e9}' | '\u{2329}' | '\u{232a}' => Some(0.39),
        _ => None,
    };
    if let Some(width) = special {
        width
    } else if in_ranges(c, ZERO_WIDTH) {
        0.0
    } else if c.is_ascii_lowercase() || c.is_ascii_digit() {
        0.5
    } else if c.is_ascii_uppercase() || ('\u{391}'..='\u{3a9}').contains(&c) {
        0.7
    } else if ('\u{3b1}'..='\u{3f6}').contains(&c) {
        0.55
    } else if ('\u{27f0}'..='\u{27ff}').contains(&c) {
        1.6
    } else if ('\u{2190}'..='\u{21ff}').contains(&c) || ('\u{2900}'..='\u{297f}').contains(&c) {
        0.95
    } else if LARGE_OPS.contains(&c) {
        0.9
    } else if INTEGRALS.contains(&c) {
        0.5
    } else if in_ranges(c, OPERATORS) {
        0.78
    } else if ('\u{1d400}'..='\u{1d7ff}').contains(&c) || ('\u{2100}'..='\u{214f}').contains(&c) {
        0.72
    } else if in_ranges(c, WIDE) {
        1.0
    } else {
        0.6
    }
}

/// The extent of `c` above and below the baseline at font size 1.
fn extent(c: char) -> (f64, f64) {
    let special = match c {
        ' ' | '\u{a0}' | '\u{205f}' => Some((0.0, 0.0)),
        'g' | 'p' | 'q' | 'y' => Some((0.46, 0.22)),
        'j' => Some((0.66, 0.22)),
        'a' | 'c' | 'e' | 'm' | 'n' | 'o' | 'r' | 's' | 'u' | 'v' | 'w' | 'x' | 'z' => {
            Some((0.46, 0.0))
        }
        'i' => Some((0.66, 0.0)),
        't' => Some((0.6, 0.0)),
        'f' => Some((0.7, 0.2)),
        'Q' => Some((0.68, 0.15)),
        '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/' | '\\' | '\u{2016}' | '\u{2225}' => {
            Some((0.75, 0.25))
        }
        '\u{2308}'..='\u{230b}' | '\u{27e8}' | '\u{27e9}' | '\u{2329}' | '\u{232a}' => {
            Some((0.75, 0.25))
        }
        ',' | ';' => Some((0.45, 0.2)),
        '.' => Some((0.1, 0.0)),
        ':' => Some((0.45, 0.0)),
        '\u{3b2}' | '\u{3b6}' | '\u{3be}' | '\u{3c6}' | '\u{3c8}' | '\u{3d5}' => Some((0.7, 0.2)),
        '\u{3b3}' | '\u{3b7}' | '\u{3bc}' | '\u{3c1}' | '\u{3c7}' | '\u{3f1}' => Some((0.46, 0.2)),
        '\u{3b4}' | '\u{3b8}' | '\u{3bb}' | '\u{3d1}' => Some((0.7, 0.0)),
        '+' | '-' | '=' | '<' | '>' | '\u{d7}' | '\u{f7}' | '\u{b1}' | '\u{2212}' | '\u{2213}' => {
            Some((0.58, 0.08))
        }
        '\u{2032}' | '\u{2033}' | '\u{2034}' => Some((0.75, 0.0)),
        _ => None,
    };
    if let Some(extent) = special {
        extent
    } else if in_ranges(c, ZERO_WIDTH) {
        (0.0, 0.0)
    } else if c.is_ascii_lowercase() || c.is_ascii_uppercase() || c.is_ascii_digit() {
        (0.69, 0.0)
    } else if ('\u{391}'..='\u{3a9}').contains(&c) {
        (0.68, 0.0)
    } else if ('\u{3b1}'..='\u{3f6}').contains(&c) {
        (0.46, 0.0)
    } else if LARGE_OPS.contains(&c) {
        (0.75, 0.25)
    } else if INTEGRALS.contains(&c) {
        (0.8, 0.3)
    } else if ('\u{2190}'..='\u{21ff}').contains(&c) || ('\u{27f0}'..='\u{27ff}').contains(&c) {
        (0.5, 0.0)
    } else if in_ranges(c, OPERATORS) {
        (0.6, 0.1)
    } else if in_ranges(c, WIDE) {
        (0.8, 0.12)
    } else {
        (0.7, 0.1)
    }
}

/// The estimated box of `text` in `font` at font size 1.
pub(super) fn measure(text: &str, font: Font) -> Metrics {
    let mut m = Metrics::default();
    for c in text.chars() {
        let advance = match font.family {
            Family::Mono if !in_ranges(c, WIDE) && !in_ranges(c, ZERO_WIDTH) => 0.525,
            _ => width(c),
        };
        m.width += if font.bold { advance * 1.05 } else { advance };
        let (ascent, descent) = extent(c);
        m.ascent = m.ascent.max(ascent);
        m.descent = m.descent.max(descent);
    }
    // The italic correction: a slanted letter leans past its advance.
    // An italic `f` also hangs past its advance on the left.
    match text.chars().last() {
        Some('f') if font.italic => m.width += 0.14,
        Some(c) if font.italic && c.is_alphabetic() => m.width += 0.06,
        _ => {}
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_adds_widths_and_takes_the_largest_extent() {
        let m = measure("xy", Font::default());
        assert!((m.width - 1.0).abs() < 1e-9);
        assert!((m.ascent - 0.46).abs() < 1e-9);
        assert!((m.descent - 0.22).abs() < 1e-9);
        assert!(is_large_op("\u{2211}") && is_large_op("\u{222b}"));
        assert!(is_integral("\u{222b}") && !is_integral("\u{2211}"));
        assert!(!is_large_op("+"));
    }
}

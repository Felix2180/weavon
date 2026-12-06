//! Bidirectional reordering, line break opportunities and script detection.

use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};

/// The direction of a run of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Left to right.
    Ltr,
    /// Right to left.
    Rtl,
}

/// A run of text with one embedding level, in visual order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BidiRun {
    /// The byte range of the run in the paragraph text.
    pub range: Range<usize>,
    /// The resolved embedding level (even is left to right).
    pub level: u8,
    /// The direction of the run.
    pub direction: Direction,
}

/// Splits text into runs with the Unicode Bidirectional Algorithm (UAX #9)
/// and returns the runs in visual order.
///
/// The text can have more than one paragraph. Paragraphs stay in logical
/// order. `base_dir` sets the paragraph direction; `None` finds it from the
/// first strong character.
pub fn reorder_bidi(paragraph: &str, base_dir: Option<Direction>) -> Vec<BidiRun> {
    let level = base_dir.map(|d| match d {
        Direction::Ltr => Level::ltr(),
        Direction::Rtl => Level::rtl(),
    });
    let info = BidiInfo::new(paragraph, level);
    let mut out = Vec::new();
    for para in &info.paragraphs {
        let (levels, runs) = info.visual_runs(para, para.range.clone());
        for run in runs {
            let level = levels.get(run.start).map_or(0, |l| l.number());
            out.push(BidiRun {
                range: run,
                level,
                direction: if level % 2 == 0 {
                    Direction::Ltr
                } else {
                    Direction::Rtl
                },
            });
        }
    }
    out
}

/// Returns the base direction of `paragraph` from its first strong
/// directional character (UAX #9 rules P2 and P3), defaulting to
/// [`Direction::Ltr`].
pub fn paragraph_direction(paragraph: &str) -> Direction {
    let info = BidiInfo::new(paragraph, None);
    info.paragraphs.first().map_or(Direction::Ltr, |para| {
        if para.level.is_rtl() {
            Direction::Rtl
        } else {
            Direction::Ltr
        }
    })
}

/// A position where a line can break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreakOpportunity {
    /// The byte offset of the first character of the next line.
    pub offset: usize,
    /// True when the line must break here (after a hard line break, and at
    /// the end of the text).
    pub mandatory: bool,
}

/// Characters that must not start a line (Japanese kinsoku shori).
const NO_LINE_START: &str =
    "、。，．・：；？！）」』】〉》〕］｝ーぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ";

/// Characters that must not end a line (Japanese kinsoku shori).
const NO_LINE_END: &str = "（「『【〈《〔［｛";

/// Returns the line break opportunities of `text` from the Unicode Line
/// Breaking Algorithm (UAX #14), with the CJK kinsoku rules on top.
///
/// The last opportunity is the end of the text. Example: `"a b"` gives the
/// offsets 2 and 3.
pub fn line_break_opportunities(text: &str) -> Vec<BreakOpportunity> {
    unicode_linebreak::linebreaks(text)
        .filter_map(|(offset, kind)| {
            let mandatory = kind == unicode_linebreak::BreakOpportunity::Mandatory;
            if !mandatory {
                let next = text.get(offset..).and_then(|s| s.chars().next());
                let prev = text.get(..offset).and_then(|s| s.chars().next_back());
                if next.is_some_and(|c| NO_LINE_START.contains(c))
                    || prev.is_some_and(|c| NO_LINE_END.contains(c))
                {
                    return None;
                }
            }
            Some(BreakOpportunity { offset, mandatory })
        })
        .collect()
}

/// The scripts that need a complex shaper (reordering, conjuncts or mark
/// positioning) that this crate does not have.
const COMPLEX: &[(u32, u32, &str)] = &[
    (0x0900, 0x097F, "Devanagari"),
    (0x0980, 0x09FF, "Bengali"),
    (0x0A00, 0x0A7F, "Gurmukhi"),
    (0x0A80, 0x0AFF, "Gujarati"),
    (0x0B00, 0x0B7F, "Oriya"),
    (0x0B80, 0x0BFF, "Tamil"),
    (0x0C00, 0x0C7F, "Telugu"),
    (0x0C80, 0x0CFF, "Kannada"),
    (0x0D00, 0x0D7F, "Malayalam"),
    (0x0D80, 0x0DFF, "Sinhala"),
    (0x0E00, 0x0E7F, "Thai"),
    (0x0E80, 0x0EFF, "Lao"),
    (0x0F00, 0x0FFF, "Tibetan"),
    (0x1000, 0x109F, "Myanmar"),
    (0x1780, 0x17FF, "Khmer"),
    (0x19E0, 0x19FF, "Khmer"),
    (0xA8E0, 0xA8FF, "Devanagari"),
    (0xA9E0, 0xA9FF, "Myanmar"),
    (0xAA60, 0xAA7F, "Myanmar"),
];

/// Returns the name of the script of `c` if that script needs a complex
/// shaper (Indic and Southeast Asian scripts), else `None`.
pub fn needs_complex_shaper(c: char) -> Option<&'static str> {
    let cp = u32::from(c);
    COMPLEX
        .iter()
        .find(|(lo, hi, _)| (*lo..=*hi).contains(&cp))
        .map(|(_, _, name)| *name)
}

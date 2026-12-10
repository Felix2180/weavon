//! Muse block helpers: white space, regions and anchor columns.

use weavon_ast::{Block, Inline};

use super::State;
use crate::CrateResult as Result;
use crate::Format;

impl State<'_> {
    /// Parses text whose line starts are the first column of a source line,
    /// so that a Muse line there can start with an anchor.
    pub(super) fn muse_text(&mut self, text: &str, depth: usize) -> Result<Vec<Inline>> {
        let outer = self.inline.anchor_depth;
        if self.open_lists == 0 {
            self.inline.anchor_depth = Some(depth);
        }
        let xs = self.inline.parse(text, depth);
        self.inline.anchor_depth = outer;
        xs
    }
}

pub(super) enum MuseRegion {
    Example,
    Verse,
}

impl MuseRegion {
    pub(super) fn from_open_tag(tag: &str) -> Option<Self> {
        match tag {
            "<example>" => Some(Self::Example),
            "<verse>" => Some(Self::Verse),
            _ => None,
        }
    }

    pub(super) fn close_tag(&self) -> &'static str {
        match self {
            Self::Example => "</example>",
            Self::Verse => "</verse>",
        }
    }
}

/// Muse white space in a line: a space, a tab or a carriage return.
const MUSE_BLANK: [char; 3] = [' ', '\t', '\r'];

/// Trims a line. Muse white space is `MUSE_BLANK`.
pub(super) fn trim_line(format: Format, line: &str) -> &str {
    if format == Format::Muse {
        line.trim_matches(MUSE_BLANK)
    } else {
        line.trim()
    }
}

/// Trims the start of a line in the same way as `trim_line`.
pub(super) fn trim_line_start(format: Format, line: &str) -> &str {
    if format == Format::Muse {
        line.trim_start_matches(MUSE_BLANK)
    } else {
        line.trim_start()
    }
}

/// Trims a paragraph line. A Muse line with leading white space keeps one
/// space, so an anchor can start only in the first column of a source line.
pub(super) fn muse_indent_mark(format: Format, line: &str) -> &str {
    let text = trim_line(format, line);
    let indent = line.len() - trim_line_start(format, line).len();
    if format == Format::Muse && indent > 0 && !text.is_empty() {
        weavon_core::shared::str_from(line, indent - 1).trim_end_matches(MUSE_BLANK)
    } else {
        text
    }
}

pub(super) fn verse_line(line: &str) -> String {
    let body = line.trim_start_matches(' ');
    weavon_data::concat2(&("\u{a0}".repeat(line.len() - body.len())), body)
}

pub(super) fn close_muse_region(outer: &mut Vec<Block>, inner: Vec<Block>, close: &str) {
    if close == "</quote>" {
        outer.push(Block::BlockQuote(inner));
    } else {
        outer.extend(inner);
    }
}

pub(super) fn muse_region(line: &str) -> Option<&'static str> {
    match line {
        "<quote>" => Some("</quote>"),
        "<center>" => Some("</center>"),
        "<right>" => Some("</right>"),
        _ => None,
    }
}

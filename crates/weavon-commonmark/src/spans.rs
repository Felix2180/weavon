//! Source spans for [`weavon_core::Context::track_source_spans`].
//!
//! The block parser records points: a line from 1 and a column from 1 that
//! counts the characters of the line after tab expansion. This module maps
//! the points back to byte offsets of the reader input.

use std::cell::RefCell;
use std::ops::Range;

use weavon_core::{LineIndex, NodeKind, SourceSpan, SpanRecorder};

use crate::sourcepos::{Anchor, BlockPos, Point};

/// The inline spans of one inline parse: offsets into the trimmed text.
pub(crate) type InlineSink = RefCell<Vec<(NodeKind, Range<usize>)>>;

/// Maps the points of the parser to offsets of the reader input.
pub(crate) struct SpanMap {
    text: String,
    lines: LineIndex,
    tab_stop: usize,
}

impl SpanMap {
    pub(crate) fn new(text: String, tab_stop: i64) -> Self {
        SpanMap {
            lines: LineIndex::new(&text),
            text,
            tab_stop: usize::try_from(tab_stop).unwrap_or(4).max(1),
        }
    }

    /// Returns the byte offset of a point. A column after the end of the
    /// line gives the end of the line.
    pub(crate) fn offset(&self, point: Point) -> Option<usize> {
        let range = self
            .lines
            .line_range(&self.text, point.line.checked_sub(1)?)?;
        let row = self.text.get(range.clone())?;
        let mut col = 1;
        for (index, c) in row.char_indices() {
            if col >= point.col {
                return Some(range.start + index);
            }
            col = match c {
                '\t' => col + self.tab_stop - (col - 1) % self.tab_stop,
                _ => col + 1,
            };
        }
        Some(range.end)
    }

    /// Returns the span of a block. The end point is the start of the line
    /// after the block, so the span ends at the end of the line before it.
    pub(crate) fn block_span(&self, pos: &BlockPos) -> Option<SourceSpan> {
        let (first, end) = pos.bounds()?;
        let start = self.offset(first)?;
        let end = if end.col == 1 && end.line > first.line {
            let previous = Point {
                line: end.line - 1,
                col: usize::MAX,
            };
            self.offset(previous)?
        } else {
            self.offset(end)?
        };
        // A container can count the blank lines after it.
        let text = self.text.get(start..end.max(start))?;
        let end = start + text.trim_end().len();
        SourceSpan::from_range(start..end)
    }

    /// Returns the span of an inline: `range` holds offsets into the inline
    /// text after the first `origin` bytes of the block content.
    pub(crate) fn inline_span(
        &self,
        content: &str,
        anchors: &[Anchor],
        origin: usize,
        range: Range<usize>,
    ) -> Option<SourceSpan> {
        let start = self.content_offset(content, anchors, origin + range.start)?;
        let end = self.content_offset(content, anchors, origin + range.end)?;
        SourceSpan::from_range(start..end.max(start))
    }

    /// Maps an offset of the block content to an offset of the input.
    fn content_offset(&self, content: &str, anchors: &[Anchor], at: usize) -> Option<usize> {
        let index = anchors.partition_point(|a| a.offset <= at).checked_sub(1)?;
        let anchor = anchors[index];
        let chars = content.get(anchor.offset..at)?.chars().count();
        self.offset(Point {
            line: anchor.point.line,
            col: anchor.point.col + chars,
        })
    }
}

/// The span state of one conversion.
pub(crate) struct Spans {
    pub(crate) map: SpanMap,
    pub(crate) recorder: RefCell<SpanRecorder>,
}

impl Spans {
    pub(crate) fn record(&self, kind: NodeKind, span: SourceSpan) {
        self.recorder.borrow_mut().record(kind, span);
    }
}

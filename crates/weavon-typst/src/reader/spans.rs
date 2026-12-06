//! Source spans for `Context::track_source_spans`.
//!
//! The marks of the parser hold slices of the source text, so the place of
//! a mark is the place of its slices. This module records the blocks and
//! the inline elements of the markup of the main file. The evaluation can
//! make more nodes, for example from a function call; the alignment of the
//! [`SpanRecorder`] skips the nodes without a record.

use weavon_core::{NodeKind, SourceSpan, SpanRecorder};

use super::parser::{Arg, Expr, Kind, Mark};

fn link_call_args<'a>(expr: &'a Expr<'a>) -> Option<&'a [Arg<'a>]> {
    let Kind::Call(callee, args) = &expr.kind else {
        return None;
    };
    let is_link = match &callee.kind {
        Kind::Name("link") => true,
        Kind::Field(base, fields) => {
            matches!(base.kind, Kind::Name("std")) && fields.as_slice() == ["link"]
        }
        _ => false,
    };
    (is_link && !args.is_empty()).then_some(args.as_slice())
}

struct Walk<'s> {
    source: &'s str,
    recorder: SpanRecorder,
}

impl Walk<'_> {
    /// Returns the offset of a slice of the source.
    fn offset(&self, slice: &str) -> Option<usize> {
        let base = self.source.as_ptr() as usize;
        let at = slice.as_ptr() as usize;
        (at >= base && at + slice.len() <= base + self.source.len()).then(|| at - base)
    }

    fn range(&self, slice: &str) -> Option<(usize, usize)> {
        self.offset(slice).map(|start| (start, start + slice.len()))
    }

    /// Moves `start` back over the characters of `chars`.
    fn back(&self, start: usize, chars: &[char]) -> usize {
        let head = self.source.get(..start).unwrap_or("");
        head.trim_end_matches(chars).len()
    }

    /// Moves `end` forward over the characters of `chars`.
    fn forward(&self, end: usize, chars: &[char]) -> usize {
        let tail = self.source.get(end..).unwrap_or("");
        end + (tail.len() - tail.trim_start_matches(chars).len())
    }

    fn union(&self, marks: &[Mark<'_>]) -> Option<(usize, usize)> {
        marks
            .iter()
            .filter_map(|mark| self.bounds(mark))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// Returns the source range of a mark with its delimiters.
    fn bounds(&self, mark: &Mark<'_>) -> Option<(usize, usize)> {
        match mark {
            Mark::Text(text) => self.range(text),
            Mark::Styled(_, body) => {
                let (start, end) = self.union(body)?;
                let start = start
                    .saturating_sub(usize::from(self.source.get(..start)?.ends_with(['*', '_'])));
                let end = end + usize::from(self.source.get(end..)?.starts_with(['*', '_']));
                Some((start, end))
            }
            Mark::Heading(_, title, id) => {
                let (start, end) = self.union(title)?;
                let start = self.back(start, &['=', ' ', '\t']);
                let end = match self.range(id) {
                    Some((_, label_end)) if !id.is_empty() => {
                        self.forward(label_end.max(end), &['>'])
                    }
                    _ => end,
                };
                Some((start, end))
            }
            Mark::Raw(lang, code, _) => {
                let (code_start, code_end) = self.range(code)?;
                let start = match self.range(lang) {
                    Some((lang_start, _)) if !lang.is_empty() => lang_start.min(code_start),
                    _ => code_start,
                };
                let start = self.back(start, &['`']);
                let end = self.forward(self.forward(code_end, &[' ', '\n', '\r']), &['`']);
                Some((start, end))
            }
            Mark::Math(math, start) => {
                let (_, end) = self.range(math)?;
                Some((*start, self.forward(self.forward(end, &[' ']), &['$'])))
            }
            Mark::Link(url) => self.range(url),
            Mark::Reference(id, _) => {
                let (start, end) = self.range(id)?;
                Some((self.back(start, &['@']), end))
            }
            Mark::Label(id, _) => {
                let (start, end) = self.range(id)?;
                Some((self.back(start, &['<']), self.forward(end, &['>'])))
            }
            Mark::List(marker, _, contents) => {
                let (start, _) = self.range(marker)?;
                let end = self
                    .union(contents)
                    .map_or(start + marker.len(), |(_, end)| end);
                Some((start, end))
            }
            Mark::Term(_, term, desc) => {
                let (start, end) = self.union(term).or_else(|| self.union(desc))?;
                let end = self.union(desc).map_or(end, |(_, e)| e.max(end));
                Some((self.back(start, &['/', ' ']), end))
            }
            Mark::Expression(expr) if link_call_args(expr).is_some() => {
                let start = if self
                    .source
                    .get(..expr.pos)
                    .is_some_and(|prefix| prefix.ends_with('#'))
                {
                    expr.pos - 1
                } else {
                    expr.pos
                };
                Some((start, expr.end.max(start)))
            }
            Mark::Expression(_)
            | Mark::Space
            | Mark::Break(_)
            | Mark::Paragraph(_)
            | Mark::Escape(_) => None,
        }
    }

    fn record(&mut self, kind: NodeKind, (start, end): (usize, usize)) {
        if let Some(span) = SourceSpan::from_range(start..end.max(start))
            && span.is_valid_in(self.source)
        {
            self.recorder.record(kind, span);
        }
    }

    /// Records the inline elements of a list of marks.
    fn inlines(&mut self, marks: &[Mark<'_>]) {
        for mark in marks {
            self.inline(mark);
        }
    }

    fn inline(&mut self, mark: &Mark<'_>) {
        let kind = match mark {
            Mark::Styled(name, body) => {
                self.inlines(body);
                match *name {
                    "strong" => NodeKind::Strong,
                    "emph" => NodeKind::Emph,
                    _ => return,
                }
            }
            Mark::Raw(_, _, false) => NodeKind::Code,
            Mark::Math(..) => NodeKind::Math,
            Mark::Link(_) => NodeKind::Link,
            Mark::Expression(expr) => {
                let Some(args) = link_call_args(expr) else {
                    return;
                };
                if let Some(body) = args.get(1)
                    && let Kind::Content(marks) = &body.expr.kind
                {
                    self.inlines(marks);
                }
                NodeKind::Link
            }
            _ => return,
        };
        if let Some(bounds) = self.bounds(mark) {
            self.record(kind, bounds);
        }
    }

    /// Records the blocks of the top-level markup.
    fn blocks(&mut self, marks: &[Mark<'_>]) {
        let mut paragraph: Option<(usize, usize)> = None;
        let mut index = 0;
        while let Some(mark) = marks.get(index) {
            index += 1;
            match mark {
                Mark::Paragraph(_) => self.flush(&mut paragraph),
                Mark::Heading(_, title, _) => {
                    self.flush(&mut paragraph);
                    self.inlines(title);
                    if let Some(bounds) = self.bounds(mark) {
                        self.record(NodeKind::Header, bounds);
                    }
                }
                Mark::Raw(_, _, true) => {
                    self.flush(&mut paragraph);
                    if let Some(bounds) = self.bounds(mark) {
                        self.record(NodeKind::CodeBlock, bounds);
                    }
                }
                Mark::List(marker, indent, _) => {
                    self.flush(&mut paragraph);
                    index = self.list(marks, index - 1, marker, *indent);
                }
                Mark::Term(..) => self.flush(&mut paragraph),
                Mark::Expression(expr)
                    if matches!(
                        expr.kind,
                        Kind::Let(..) | Kind::Set(..) | Kind::Show(..) | Kind::Import(..)
                    ) => {}
                _ => {
                    self.inline(mark);
                    if let Some((start, end)) = self.bounds(mark) {
                        paragraph = Some(match paragraph {
                            Some((a, b)) => (a.min(start), b.max(end)),
                            None => (start, end),
                        });
                    }
                }
            }
        }
        self.flush(&mut paragraph);
    }

    fn flush(&mut self, paragraph: &mut Option<(usize, usize)>) {
        if let Some(bounds) = paragraph.take() {
            self.record(NodeKind::Para, bounds);
        }
    }

    /// Records a list of items with the same marker kind and indentation,
    /// from `first`. Returns the index after the list.
    fn list(&mut self, marks: &[Mark<'_>], first: usize, marker: &str, indent: usize) -> usize {
        let ordered = marker != "-";
        let mut index = first;
        let mut list: Option<(usize, usize)> = None;
        while let Some(mark) = marks.get(index) {
            match mark {
                Mark::List(m, i, contents) if *i == indent && (*m != "-") == ordered => {
                    self.inlines(contents);
                    if let Some(content) = self.union(contents) {
                        self.record(NodeKind::Plain, content);
                    }
                    if let Some((start, end)) = self.bounds(mark) {
                        self.record(NodeKind::Item, (start, end));
                        list = Some(list.map_or((start, end), |(a, _)| (a, end)));
                    }
                    index += 1;
                }
                Mark::Break(_) | Mark::Space => index += 1,
                _ => break,
            }
        }
        if let Some(bounds) = list {
            let kind = if ordered {
                NodeKind::OrderedList
            } else {
                NodeKind::BulletList
            };
            self.record(kind, bounds);
        }
        index.max(first + 1)
    }
}

/// Records the spans of the marks of the main file.
pub(super) fn record(source: &str, marks: &[Mark<'_>], recorder: SpanRecorder) -> SpanRecorder {
    let mut walk = Walk { source, recorder };
    walk.blocks(marks);
    walk.recorder
}

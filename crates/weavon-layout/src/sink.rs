//! Re-exports the hot streaming layout sink from `weavon-layout-core` and
//! provides cold [`Doc`] conversion (`tape_to_doc`).

pub use weavon_layout_core::sink::{
    DeferredCr, FastLine, FastLineCheckpoint, Mark, Sink, Tape, TapeEvent,
};

use crate::text::NodeText;
use crate::{Doc, Node};

/// Makes the document that the events of `tape` describe.
#[cold]
#[inline(never)]
pub fn tape_to_doc(tape: &Tape) -> Doc {
    enum Open {
        Prefix(String),
        Flush,
    }
    let mut stack: Vec<(Open, Doc)> = Vec::new();
    let mut current = Doc::default();
    tape.for_each_event(|ev| {
        let doc = match ev {
            TapeEvent::Text(text, width) => Doc(Node::Text(width, NodeText::copy(text))),
            TapeEvent::Space => Doc(Node::BreakingSpace),
            TapeEvent::Cr => Doc(Node::CarriageReturn),
            TapeEvent::NewLine => Doc(Node::NewLine),
            TapeEvent::Blank(n) => Doc(Node::BlankLines(n)),
            TapeEvent::Prefix(prefix) => {
                let outer = std::mem::take(&mut current);
                stack.push((Open::Prefix(prefix.to_owned()), outer));
                return;
            }
            TapeEvent::Flush => {
                let outer = std::mem::take(&mut current);
                stack.push((Open::Flush, outer));
                return;
            }
            TapeEvent::AfterBreak(text) => crate::after_break(text),
            TapeEvent::Close => {
                let Some((open, outer)) = stack.pop() else {
                    return;
                };
                let inner = std::mem::replace(&mut current, outer);
                match open {
                    Open::Prefix(prefix) => crate::prefixed(&prefix, inner),
                    Open::Flush => crate::flush(inner),
                }
            }
        };
        current += doc;
    });
    while let Some((open, outer)) = stack.pop() {
        let inner = std::mem::replace(&mut current, outer);
        current += match open {
            Open::Prefix(prefix) => crate::prefixed(&prefix, inner),
            Open::Flush => crate::flush(inner),
        };
    }
    current
}

/// Makes the tape of `doc`, or returns `None` when `doc` has a node that a
/// tape has no event for: a block, a border, a style, a link or content
/// before non-blank content.
pub fn doc_to_tape(doc: &Doc) -> Option<Tape> {
    enum Step<'a> {
        Visit(&'a Doc),
        Close,
    }
    let mut tape = Tape::default();
    let mut steps = vec![Step::Visit(doc)];
    while let Some(step) = steps.pop() {
        let doc = match step {
            Step::Visit(doc) => doc,
            Step::Close => {
                tape.close();
                continue;
            }
        };
        match &doc.0 {
            Node::Empty => {}
            Node::Text(width, text) => tape.text_with_width(text.as_str(), *width),
            Node::BreakingSpace => tape.space(),
            Node::CarriageReturn => tape.cr(),
            Node::NewLine => tape.newline(),
            Node::BlankLines(n) => tape.blanklines(*n),
            Node::AfterBreak(text) => tape.after_break(text),
            Node::Concat(items, _) => steps.extend(items.iter().rev().map(Step::Visit)),
            Node::Prefixed(_, inner) | Node::Flush(_, inner) if inner.is_empty() => {}
            Node::Prefixed(prefix, inner) => {
                tape.open_prefix(prefix);
                steps.push(Step::Close);
                steps.push(Step::Visit(inner));
            }
            Node::Flush(_, inner) => {
                tape.open_flush();
                steps.push(Step::Close);
                steps.push(Step::Visit(inner));
            }
            Node::Block(..)
            | Node::VFill(..)
            | Node::BeforeNonBlank(..)
            | Node::Styled(..)
            | Node::Linked(..) => return None,
        }
    }
    Some(tape)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{after_break, blanklines, cr, flush, literal, nest, prefixed, space};

    /// A small random number generator, so that the test needs no crate.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % n as u64).unwrap_or(0)
        }
    }

    const PIECES: &[&str] = &[
        "a",
        "bc",
        "word",
        "longerword",
        " ",
        "  ",
        "x y",
        "\n",
        "a\nb",
        "\n\n",
        "語",
        "\u{301}",
        "e\u{301}",
        "\u{200D}",
        "\u{1F44B}",
        "\u{1F3FD}",
        "\u{1F44B}\u{1F3FD}",
        "\u{7}",
        "\t",
        "&amp;",
        "\u{FE0F}",
        "",
    ];

    /// Builds a random program twice: as a document and in a sink.
    fn program(rng: &mut Rng, depth: usize, doc: &mut Doc, sink: &mut Sink) {
        let count = rng.below(8);
        for _ in 0..count {
            match rng.below(15) {
                0..=3 => {
                    let text = PIECES[rng.below(PIECES.len())];
                    *doc += literal(text);
                    sink.text(text);
                }
                4 => {
                    let parts = [
                        PIECES[rng.below(PIECES.len())],
                        PIECES[rng.below(PIECES.len())],
                    ];
                    *doc += Doc::literal_parts(&parts);
                    sink.text_parts(&parts);
                }
                5 | 6 => {
                    *doc += space();
                    sink.space();
                }
                7 => {
                    *doc += cr();
                    sink.cr();
                }
                14 => {
                    *doc += Doc(Node::NewLine);
                    sink.newline();
                }
                8 => {
                    let n = rng.below(3);
                    *doc += blanklines(n);
                    sink.blanklines(n);
                }
                9 if depth < 5 => {
                    let indent = rng.below(4);
                    let mut inner = Doc::default();
                    sink.open_nest(indent);
                    program(rng, depth + 1, &mut inner, sink);
                    sink.close();
                    *doc += nest(indent, inner);
                }
                10 if depth < 5 => {
                    let prefix = ["> ", "|", " >  ", "\u{3000}"][rng.below(4)];
                    let mut inner = Doc::default();
                    sink.open_prefix(prefix);
                    program(rng, depth + 1, &mut inner, sink);
                    sink.close();
                    *doc += prefixed(prefix, inner);
                }
                11 if depth < 5 => {
                    let mut inner = Doc::default();
                    sink.open_flush();
                    program(rng, depth + 1, &mut inner, sink);
                    sink.close();
                    *doc += flush(inner);
                }
                12 => {
                    let text = [".", "\\&", "", "x\ny"][rng.below(4)];
                    *doc += after_break(text);
                    sink.after_break(text);
                }
                13 if depth < 5 => {
                    // A recorded part, replayed.
                    let mut inner = Doc::default();
                    sink.begin();
                    program(rng, depth + 1, &mut inner, sink);
                    let tape = sink.end();
                    assert_eq!(tape.is_empty(), inner.is_empty());
                    assert_eq!(tape.height(), inner.height());
                    sink.append(&tape);
                    sink.recycle(tape);
                    *doc += inner;
                }
                _ => {
                    *doc += literal("w");
                    sink.text("w");
                }
            }
        }
    }

    #[test]
    fn random_programs_render_as_documents() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for case in 0..40_000 {
            let width = match rng.below(4) {
                0 => None,
                _ => Some(rng.below(14)),
            };
            let limit = if rng.below(4) == 0 {
                rng.below(40)
            } else {
                usize::MAX
            };
            let mut doc = Doc::default();
            let mut sink = Sink::new(width, limit);
            let mut recorder = Sink::recorder();
            let seed = rng.next();
            program(&mut Rng(seed | 1), 0, &mut doc, &mut sink);
            program(&mut Rng(seed | 1), 0, &mut Doc::default(), &mut recorder);
            let expected = doc.render_limited_width(width, limit);
            assert_eq!(sink.finish(), expected, "case {case}: {doc:?} at {width:?}");
            let tape = recorder.into_tape();
            assert_eq!(tape_to_doc(&tape), doc, "case {case}");
            assert_eq!(
                tape.render_limited_until(width, limit, None),
                expected,
                "case {case}"
            );
            assert_eq!(tape.is_empty(), doc.is_empty());
            assert_eq!(tape.height(), doc.height(), "case {case}: {doc:?}");
            let mut made = doc_to_tape(&doc).expect("each node has an event");
            assert_eq!(
                made.render_limited_until(width, limit, None),
                expected,
                "case {case}: {doc:?}"
            );
            made.remove_final_newline();
            assert_eq!(
                made.render(width),
                crate::remove_final_newline(doc).render(width),
                "case {case}"
            );
        }
    }

    #[test]
    fn a_long_word_after_a_space_breaks_the_line() {
        let mut sink = Sink::new(Some(10), usize::MAX);
        for word in ["aaaa", "bbbb", "cccccccccccc", "d"] {
            sink.text(word);
            sink.space();
        }
        assert_eq!(sink.finish().as_deref(), Some("aaaa bbbb\ncccccccccccc\nd"));
    }

    #[test]
    fn widths_of_nested_parts_do_not_count_for_a_space() {
        // The text in the nested level is not part of the look-ahead.
        let doc = literal("aaaa") + space() + nest(0, literal("bbbbbbbbbb")) + literal("c");
        let mut sink = Sink::new(Some(6), usize::MAX);
        sink.text("aaaa");
        sink.space();
        sink.open_nest(0);
        sink.text("bbbbbbbbbb");
        sink.close();
        sink.text("c");
        assert_eq!(sink.finish(), Some(doc.render(Some(6))));
    }

    #[test]
    fn a_mark_counts_a_recording_only_when_it_is_appended() {
        let mut sink = Sink::new(None, usize::MAX);
        let mark = sink.mark();
        sink.begin();
        sink.text("a");
        let tape = sink.end();
        assert!(!sink.wrote_since(mark));
        sink.append(&tape);
        assert!(sink.wrote_since(mark));
    }

    #[test]
    fn an_empty_container_is_no_item() {
        let mut sink = Sink::recorder();
        sink.open_nest(2);
        sink.open_flush();
        sink.close();
        sink.close();
        assert!(sink.into_tape().is_empty());
        let mut sink = Sink::new(None, usize::MAX);
        sink.text("a");
        sink.cr();
        sink.open_nest(2);
        sink.close();
        sink.cr();
        sink.text("b");
        assert_eq!(sink.finish().as_deref(), Some("a\nb"));
    }

    #[test]
    fn the_byte_limit_stops_the_layout() {
        let mut sink = Sink::new(None, 3);
        sink.text("abcd");
        assert_eq!(sink.finish(), None);
        let mut sink = Sink::new(None, 4);
        sink.text("abcd");
        assert_eq!(sink.finish().as_deref(), Some("abcd"));
    }

    #[test]
    fn a_deep_look_ahead_needs_no_recursion() {
        let depth = 100_000;
        let mut sink = Sink::new(Some(4), usize::MAX);
        sink.text("a");
        sink.space();
        for _ in 0..depth {
            sink.open_nest(0);
            sink.text("b");
            sink.space();
        }
        for _ in 0..depth {
            sink.close();
        }
        let out = sink.finish().unwrap_or_default();
        assert_eq!(out.matches('b').count(), depth);
    }

    #[test]
    fn defer_cr_matches_recorded_then_lines() {
        type Case = (&'static str, fn(&mut Sink));
        let cases: &[Case] = &[
            ("empty", |_| {}),
            ("empty_containers", |s| {
                s.open_nest(2);
                s.open_flush();
                s.close();
                s.close();
            }),
            ("plain_text", |s| s.text("body")),
            ("nested_container_with_text", |s| {
                s.open_nest(2);
                s.text("indented");
                s.close();
            }),
            ("inner_recording_isolated", |s| {
                s.begin();
                s.text("recorded-only");
                let _discarded = s.end();
            }),
            ("inner_recording_then_text", |s| {
                s.begin();
                s.text("later");
                let tape = s.end();
                s.append(&tape);
            }),
        ];

        for &(name, body) in cases {
            for width in [None, Some(8)] {
                let mut via_record = Sink::new(width, usize::MAX);
                via_record.text("head");
                via_record.begin();
                body(&mut via_record);
                let tape = via_record.end();
                let expected_wrote = !tape.is_empty();
                if expected_wrote {
                    via_record.cr();
                    via_record.append(&tape);
                }
                via_record.text("!");

                let mut via_defer = Sink::new(width, usize::MAX);
                via_defer.text("head");
                let d = via_defer.defer_cr();
                body(&mut via_defer);
                let actual_wrote = via_defer.end_deferred_cr(d);
                via_defer.text("!");

                assert_eq!(actual_wrote, expected_wrote, "{name} {width:?}");
                assert_eq!(via_defer.finish(), via_record.finish(), "{name} {width:?}");
            }
        }
    }

    #[test]
    fn nested_defer_cr_keeps_prefix_open_and_close_matched() {
        for width in [None, Some(12)] {
            // Exact sequence: defer -> open prefix -> nested defer -> close prefix ->
            // end nested defer -> write text -> end outer defer.
            let mut sink = Sink::new(width, usize::MAX);
            sink.text("head");
            let d1 = sink.defer_cr();
            sink.open_prefix("> ");
            let d2 = sink.defer_cr();
            sink.close();
            assert!(!sink.end_deferred_cr(d2));
            sink.text("after");
            assert!(sink.end_deferred_cr(d1));

            let doc = literal("head") + cr() + prefixed("> ", Doc::default()) + literal("after");
            assert_eq!(sink.finish(), Some(doc.render(width)));

            // Same sequence inside an active outer prefix: closing the inner deferred
            // prefix must not emit a premature close that tears down the outer prefix.
            let mut sink = Sink::new(width, usize::MAX);
            sink.open_prefix("OUT ");
            sink.text("head");
            let d1 = sink.defer_cr();
            sink.open_prefix("IN ");
            let d2 = sink.defer_cr();
            sink.close();
            assert!(!sink.end_deferred_cr(d2));
            sink.text("after");
            assert!(sink.end_deferred_cr(d1));
            sink.close();
            sink.text("!");

            let doc = prefixed(
                "OUT ",
                literal("head") + cr() + prefixed("IN ", Doc::default()) + literal("after"),
            ) + literal("!");
            assert_eq!(sink.finish(), Some(doc.render(width)));

            // Nested defer with open_nest and open_flush.
            let mut sink = Sink::new(width, usize::MAX);
            sink.open_nest(2);
            sink.text("head");
            let d1 = sink.defer_cr();
            sink.open_nest(4);
            sink.open_flush();
            let d2 = sink.defer_cr();
            sink.close();
            sink.close();
            assert!(!sink.end_deferred_cr(d2));
            sink.text("after");
            assert!(sink.end_deferred_cr(d1));
            sink.close();

            let doc = nest(
                2,
                literal("head") + cr() + nest(4, flush(Doc::default())) + literal("after"),
            );
            assert_eq!(sink.finish(), Some(doc.render(width)));
        }
    }

    #[test]
    fn text_ascii_multiline_preserves_trailing_and_leading_newlines() {
        let mut sink = Sink::new(None, usize::MAX);
        sink.text_ascii_multiline("a\n", 0);
        sink.cr();
        sink.text("b");
        assert_eq!(sink.finish(), Some("a\nb".to_string()));

        let mut fast = Sink::new(None, usize::MAX);
        fast.text_ascii_multiline("a\n", 0);
        fast.blanklines(1);
        fast.text("b");
        let mut slow = Sink::new(None, usize::MAX);
        slow.text("a\n");
        slow.blanklines(1);
        slow.text("b");
        assert_eq!(fast.finish(), slow.finish());

        let mut fast_lead = Sink::new(None, usize::MAX);
        fast_lead.text("head");
        fast_lead.blanklines(1);
        fast_lead.text_ascii_multiline("\na", 1);
        let mut slow_lead = Sink::new(None, usize::MAX);
        slow_lead.text("head");
        slow_lead.blanklines(1);
        slow_lead.text("\na");
        assert_eq!(fast_lead.finish(), slow_lead.finish());
    }
}

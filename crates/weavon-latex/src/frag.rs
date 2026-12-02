//! The layout values of the writer: a rope of recorded [`Tape`] chunks.
//!
//! A [`Doc`] represents either an empty document (`None`), a flat recorded
//! [`Tape`] chunk (`Leaf`), or an O(1) composition (`Concat`, `Nest`, `Flush`).
//! Appending tiny leaves into a trailing leaf avoids tree overhead for flat
//! word sequences, while wrapping or concatenating larger sub-documents is
//! strictly O(1) with zero event copying. Both replay ([`Doc::write_to`]) and
//! [`Drop`] are iterative so arbitrary nesting depths stay stack-safe and O(N).

use std::borrow::Cow;
#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::ops::{Add, AddAssign};

use weavon_layout::Tape;

/// The largest number of tapes in the pool of a thread.
const POOL_TAPES: usize = 256;
/// A tape that keeps more memory than this leaves the pool, so that the
/// pool keeps at most 4 MiB.
const POOL_TAPE_BYTES: usize = 16 * 1024;
/// Maximum size of a right-hand leaf that merges directly into a trailing leaf.
const SMALL_LEAF_EVENTS: usize = 16;
const SMALL_LEAF_BYTES: usize = 128;

thread_local! {
    static POOL: RefCell<Vec<Tape>> = const { RefCell::new(Vec::new()) };
    #[cfg(test)]
    static COPIED_EVENTS: Cell<usize> = const { Cell::new(0) };
}

/// Frees the tapes of the pool of this thread.
pub(crate) fn release_pool() {
    POOL.with(|pool| std::mem::take(&mut *pool.borrow_mut()));
}

fn fresh() -> Tape {
    POOL.with(|pool| pool.borrow_mut().pop())
        .unwrap_or_default()
}

fn recycle(mut tape: Tape) {
    let bytes = tape.capacity();
    if bytes == 0 || bytes > POOL_TAPE_BYTES {
        return;
    }
    tape.clear();
    POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < POOL_TAPES {
            pool.push(tape);
        }
    });
}

#[inline]
fn is_small_leaf(tape: &Tape) -> bool {
    tape.event_len() <= SMALL_LEAF_EVENTS && tape.text_len() <= SMALL_LEAF_BYTES
}

#[derive(Debug)]
enum Repr {
    /// A non-empty flat tape of layout events.
    Leaf(Tape),
    /// O(1) concatenation of two non-empty parts.
    Concat(Doc, Doc),
    /// O(1) indentation wrapper around a non-empty part.
    Nest(usize, Doc),
    /// O(1) flush wrapper around a non-empty part.
    Flush(Doc),
}

/// A part of the layout. `None` represents the empty document with zero allocations.
#[derive(Debug, Default)]
pub(crate) struct Doc(Option<Box<Repr>>);

// The writer recurses with parts in its frames, and the depth tests run it
// on a small stack.
const _: () = assert!(std::mem::size_of::<Doc>() <= 8);

impl Drop for Doc {
    fn drop(&mut self) {
        let Some(mut cur) = self.0.take() else {
            return;
        };
        let mut stack = Vec::new();
        loop {
            match *cur {
                Repr::Leaf(tape) => {
                    recycle(tape);
                    let Some(next) = stack.pop() else {
                        return;
                    };
                    cur = next;
                }
                Repr::Concat(mut left, mut right) => match (left.0.take(), right.0.take()) {
                    (Some(a), Some(b)) => {
                        stack.push(b);
                        cur = a;
                    }
                    (Some(one), None) | (None, Some(one)) => cur = one,
                    (None, None) => {
                        let Some(next) = stack.pop() else {
                            return;
                        };
                        cur = next;
                    }
                },
                Repr::Nest(_, mut inner) | Repr::Flush(mut inner) => {
                    if let Some(child) = inner.0.take() {
                        cur = child;
                    } else {
                        let Some(next) = stack.pop() else {
                            return;
                        };
                        cur = next;
                    }
                }
            }
        }
    }
}

impl PartialEq for Doc {
    fn eq(&self, other: &Doc) -> bool {
        self.flatten_tape() == other.flatten_tape()
    }
}

impl Clone for Doc {
    fn clone(&self) -> Doc {
        if self.is_empty() {
            return Doc(None);
        }
        let tape = self.flatten_tape();
        if tape.is_empty() {
            recycle(tape);
            Doc(None)
        } else {
            Doc(Some(Box::new(Repr::Leaf(tape))))
        }
    }
}

impl Doc {
    fn with(write: impl FnOnce(&mut Tape)) -> Doc {
        let mut tape = fresh();
        write(&mut tape);
        if tape.is_empty() {
            recycle(tape);
            Doc(None)
        } else {
            Doc(Some(Box::new(Repr::Leaf(tape))))
        }
    }

    fn tail_leaf_mut(&mut self) -> Option<&mut Tape> {
        match self.0.as_deref_mut()? {
            Repr::Leaf(tape) => Some(tape),
            Repr::Concat(_, right) => match right.0.as_deref_mut()? {
                Repr::Leaf(tape) => Some(tape),
                _ => None,
            },
            Repr::Nest(..) | Repr::Flush(_) => None,
        }
    }

    fn tail_tape_mut(&mut self) -> &mut Tape {
        if self.tail_leaf_mut().is_none() {
            let prev = std::mem::take(self);
            let leaf = Doc(Some(Box::new(Repr::Leaf(fresh()))));
            *self = if prev.is_empty() {
                leaf
            } else {
                Doc(Some(Box::new(Repr::Concat(prev, leaf))))
            };
        }
        match self.0.as_deref_mut() {
            Some(Repr::Leaf(tape)) => tape,
            Some(Repr::Concat(_, right)) => match right.0.as_deref_mut() {
                Some(Repr::Leaf(tape)) => tape,
                _ => unreachable!("tail leaf just inserted"),
            },
            _ => unreachable!("tail leaf just inserted"),
        }
    }

    fn flatten_tape(&self) -> Tape {
        if self.is_empty() {
            return Tape::default();
        }
        let mut sink = weavon_layout::Sink::recorder();
        self.write_to(&mut sink);
        sink.into_tape()
    }

    /// Streams all events of this part into `sink` iteratively in O(N) time.
    pub(crate) fn write_to(&self, sink: &mut weavon_layout::Sink) {
        enum Step<'a> {
            Node(&'a Repr),
            Close,
        }
        let Some(root) = self.0.as_deref() else {
            return;
        };
        let mut stack = vec![Step::Node(root)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Close => sink.close(),
                Step::Node(Repr::Leaf(tape)) => sink.append(tape),
                Step::Node(Repr::Concat(left, right)) => {
                    if let Some(r) = right.0.as_deref() {
                        stack.push(Step::Node(r));
                    }
                    if let Some(l) = left.0.as_deref() {
                        stack.push(Step::Node(l));
                    }
                }
                Step::Node(Repr::Nest(indent, inner)) => {
                    sink.open_nest(*indent);
                    stack.push(Step::Close);
                    if let Some(child) = inner.0.as_deref() {
                        stack.push(Step::Node(child));
                    }
                }
                Step::Node(Repr::Flush(inner)) => {
                    sink.open_flush();
                    stack.push(Step::Close);
                    if let Some(child) = inner.0.as_deref() {
                        stack.push(Step::Node(child));
                    }
                }
            }
        }
    }

    /// Makes a part from literal text, as `weavon_layout::literal` does.
    pub(crate) fn literal<'a>(text: impl Into<Cow<'a, str>>) -> Doc {
        let text = text.into();
        if text.is_empty() {
            return Doc(None);
        }
        Doc::with(|tape| tape.text(&text))
    }

    /// Makes a part from static text.
    pub(crate) fn literal_static(text: &'static str) -> Doc {
        Doc::literal(text)
    }

    /// Makes a part from the joined parts, as `Doc::literal_parts` does.
    pub(crate) fn literal_parts(parts: &[&str]) -> Doc {
        Doc::with(|tape| tape.text_parts(parts))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Appends literal text, as `+ literal(text)` does.
    pub(crate) fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.tail_tape_mut().text(text);
    }

    /// Appends a breakable space, as `+ space()` does.
    pub(crate) fn push_space(&mut self) {
        self.tail_tape_mut().space();
    }

    /// Renders the part as plain text, as `Doc::render` does.
    pub(crate) fn render(&self, width: Option<usize>) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut sink = weavon_layout::Sink::new(width, usize::MAX);
        self.write_to(&mut sink);
        sink.finish().unwrap_or_default()
    }

    /// Makes the document of `weavon_layout`, for a template.
    pub(crate) fn to_layout(&self) -> weavon_layout::Doc {
        if self.is_empty() {
            return weavon_layout::Doc::default();
        }
        self.flatten_tape().to_doc()
    }

    /// The differential check of the test builds: the live sink, the
    /// replay of the tape and the document of `weavon_layout` give the
    /// same text.
    #[cfg(test)]
    pub(crate) fn check_layout(&self, width: Option<usize>, text: &str) {
        let mut live = weavon_layout::Sink::new(width, usize::MAX);
        self.write_to(&mut live);
        assert_eq!(
            live.finish().as_deref(),
            Some(text),
            "the live layout differs"
        );
        assert_eq!(
            self.to_layout().render(width),
            text,
            "the streaming layout differs from the layout of the document"
        );
    }

    /// Puts this part above `other` (`$$`), as `Doc::above` does.
    #[must_use]
    pub(crate) fn above(self, other: Doc) -> Doc {
        join(self, other, Tape::cr)
    }

    /// Puts this part above `other` with a blank line between them (`$+$`).
    #[must_use]
    pub(crate) fn above_blank(self, other: Doc) -> Doc {
        join(self, other, |tape| tape.blanklines(1))
    }

    /// Joins this part and `other` with a breakable space (`<+>`).
    #[must_use]
    pub(crate) fn spaced(self, other: Doc) -> Doc {
        join(self, other, Tape::space)
    }
}

/// Joins two parts with a separator between them. An empty part gives the other part.
fn join(mut first: Doc, second: Doc, separator: impl FnOnce(&mut Tape)) -> Doc {
    if first.is_empty() {
        return second;
    }
    if !second.is_empty() {
        separator(first.tail_tape_mut());
        first += second;
    }
    first
}

impl Add for Doc {
    type Output = Doc;

    fn add(mut self, other: Doc) -> Doc {
        self += other;
        self
    }
}

impl AddAssign for Doc {
    fn add_assign(&mut self, other: Doc) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        if let Some(Repr::Leaf(rhs)) = other.0.as_deref()
            && is_small_leaf(rhs)
            && let Some(lhs) = self.tail_leaf_mut()
        {
            #[cfg(test)]
            COPIED_EVENTS.with(|c| c.set(c.get() + rhs.event_len()));
            lhs.append(rhs);
            return;
        }
        let lhs = std::mem::take(self);
        *self = Doc(Some(Box::new(Repr::Concat(lhs, other))));
    }
}

impl std::iter::Sum for Doc {
    fn sum<I: Iterator<Item = Doc>>(iter: I) -> Doc {
        let mut out = Doc::default();
        for doc in iter {
            out += doc;
        }
        out
    }
}

/// The empty part.
pub(crate) fn empty() -> Doc {
    Doc::default()
}

/// Makes a part from literal text.
pub(crate) fn literal<'a>(text: impl Into<Cow<'a, str>>) -> Doc {
    Doc::literal(text)
}

/// A breakable space.
pub(crate) fn space() -> Doc {
    Doc::with(Tape::space)
}

/// A line break that has no effect at the start of a line.
pub(crate) fn cr() -> Doc {
    Doc::with(Tape::cr)
}

/// Indents `doc` by `indent` spaces.
pub(crate) fn nest(indent: usize, doc: Doc) -> Doc {
    if doc.is_empty() {
        return doc;
    }
    Doc(Some(Box::new(Repr::Nest(indent, doc))))
}

/// Lays `doc` out against the left margin.
pub(crate) fn flush(doc: Doc) -> Doc {
    if doc.is_empty() {
        return doc;
    }
    Doc(Some(Box::new(Repr::Flush(doc))))
}

fn join_all(docs: impl IntoIterator<Item = Doc>, separator: fn(&mut Tape)) -> Doc {
    let mut out = Doc::default();
    for doc in docs {
        if doc.is_empty() {
            continue;
        }
        if !out.is_empty() {
            separator(out.tail_tape_mut());
        }
        out += doc;
    }
    out
}

/// Joins parts with a breakable space between each pair. Empty parts are skipped.
pub(crate) fn hsep(docs: impl IntoIterator<Item = Doc>) -> Doc {
    join_all(docs, Tape::space)
}

/// Puts parts above each other. Empty parts are skipped.
pub(crate) fn vcat(docs: impl IntoIterator<Item = Doc>) -> Doc {
    join_all(docs, Tape::cr)
}

/// Puts parts above each other with a blank line between each pair.
pub(crate) fn vsep(docs: impl IntoIterator<Item = Doc>) -> Doc {
    join_all(docs, |tape| tape.blanklines(1))
}

#[cfg(test)]
pub(crate) fn take_copied_events() -> usize {
    COPIED_EVENTS.with(|c| c.replace(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use weavon_ast::{Block, Inline, Meta, Pandoc};
    use weavon_core::{Context, WriterOptions};

    /// Each combinator gives the layout of its `weavon_layout` model.
    #[test]
    fn parts_render_as_the_documents_of_weavon_layout() {
        use weavon_layout as l;
        let ours = literal("\\item")
            + nest(
                2,
                vsep([
                    literal("a b") + space() + literal("ccc"),
                    empty(),
                    flush(literal("x\ny")).above(literal("z")),
                ]),
            )
            .above_blank(hsep([literal("p"), literal("q")]).spaced(literal("r")))
            + vcat([cr(), literal("s")]);
        let theirs = l::hang(
            2,
            l::literal("\\item"),
            l::vsep([
                l::literal("a b") + l::space() + l::literal("ccc"),
                l::empty(),
                l::flush(l::literal("x\ny")).above(l::literal("z")),
            ]),
        )
        .above_blank(l::hsep([l::literal("p"), l::literal("q")]).spaced(l::literal("r")))
            + l::vcat([l::cr(), l::literal("s")]);
        for width in [None, Some(1), Some(4), Some(10)] {
            assert_eq!(ours.render(width), theirs.render(width), "{width:?}");
        }
        assert_eq!(ours.to_layout(), theirs);
        assert!(nest(2, empty()).is_empty());
        assert_eq!(ours.clone(), ours);
    }

    #[test]
    fn deeply_nested_inline_commands_do_linear_work() {
        const DEPTH: usize = 64;
        const WORDS: usize = 256;

        let mut payload = Vec::with_capacity(WORDS * 2);
        for i in 0..WORDS {
            if i > 0 {
                payload.push(Inline::Space);
            }
            payload.push(Inline::Str(format!("w{i}").into()));
        }

        let mut nested = payload;
        let mut expected_open = String::new();
        for level in 0..DEPTH {
            if level % 2 == 0 {
                nested = vec![Inline::Emph(nested)];
                expected_open.insert_str(0, "\\emph{");
            } else {
                nested = vec![Inline::Strong(nested)];
                expected_open.insert_str(0, "\\textbf{");
            }
        }
        let expected_words: String = (0..WORDS)
            .map(|i| format!("w{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let expected = format!("{expected_open}{expected_words}{}", "}".repeat(DEPTH));

        let doc = Pandoc {
            meta: Meta::default(),
            blocks: vec![Block::Para(nested)],
        };
        let mut options = WriterOptions::default();
        options.wrap_text = weavon_core::WrapOption::WrapNone;
        let mut ctx = Context::pure();

        let _ = take_copied_events();
        let rendered = crate::write_latex(&doc, &options, &mut ctx).expect("write_latex");
        let copied = take_copied_events();

        assert_eq!(rendered, expected);
        // Without O(1) rope concats, 64 levels over 511 inner events copied >32,000 events.
        // With rope concats, copied events stay tiny and strictly O(1) relative to depth * WORDS.
        assert!(
            copied < WORDS,
            "expected linear work with minimal tape copying, copied {copied} events"
        );
    }
}

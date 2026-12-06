// Ported from `doclayout` 0.6 (BSD-3-Clause), Copyright John MacFarlane.
// See third_party/licences/doclayout.txt.
//! A layout sink: the layout of [`Doc::render`] without a document tree.
//!
//! A writer sends text, breakable spaces, line breaks, blank lines,
//! indents, `flush` regions and `after_break` text to a [`Sink`] in
//! output order. The sink lays the text out at once and gives the bytes
//! that [`Doc::render_limited_until`] gives for the same document.
//!
//! The layout engine of `render` first makes a flat list of items, joins
//! adjacent line breaks in each nested list, and then decides each
//! breakable space from the width of the items up to the next break. The
//! sink does the same work as the items arrive:
//!
//! - Each open level keeps its pending breaks, joined as `normalize` joins
//!   them. The sink executes them when the next item arrives or when the
//!   level ends.
//! - Without a line width, a breakable space needs no look-ahead, so the
//!   text goes to the output at once.
//! - With a line width, the sink keeps the events after a breakable space
//!   in one reused buffer up to the next break of the same level. Then it
//!   decides the space and lays out the buffer. In that buffer, each later
//!   space reads the width of its items directly, and a nested level is
//!   one step, so the work stays linear in the number of events.
//!
//! A container (`nest`, `flush`) with no content is no item, as in
//! `render`, so the sink opens a container only at its first event.
//!
//! A [`Tape`] records events in two flat buffers. A writer records a part
//! when it must measure the part ([`Tape::height`]), render it on its own
//! ([`Tape::render`]), keep it for later (notes), or give it to a template
//! ([`Tape::to_doc`]). [`Sink::append`] replays a tape.
//!
//! ```
//! use weavon_layout::Sink;
//!
//! let mut sink = Sink::new(Some(8), usize::MAX);
//! sink.open_nest(2);
//! for (index, word) in ["one", "two", "three"].into_iter().enumerate() {
//!     if index > 0 {
//!         sink.space();
//!     }
//!     sink.text(word);
//! }
//! sink.close();
//! assert_eq!(sink.finish().as_deref(), Some("  one\n  two\n  three"));
//! ```

use std::time::Instant;

use crate::operations::to_isize;
use crate::text::NodeText;
use crate::width::{chars_length, is_space, str_length};
use crate::{Doc, Node};

/// A break item: the items that `normalize` joins.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Break {
    Space,
    Cr,
    NewLine,
    Blank(usize),
}

/// One recorded event. The texts of the text, prefix and after-break
/// events are in the text buffer of the tape, in event order. `end` of a
/// container is the index of its close event, or `usize::MAX` while the
/// container is open.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Event {
    Text { len: usize, width: isize },
    Break(Break),
    Prefix { len: usize, end: usize },
    Flush { end: usize },
    Close,
    AfterBreak { len: usize },
}

/// An event with borrowed text. A text is the joined parts, with the
/// width of the joined text.
#[derive(Clone, Copy)]
enum Ev<'a> {
    Text(&'a [&'a str], isize),
    Break(Break),
    Prefix(&'a str),
    Flush,
    Close,
    AfterBreak(&'a str),
    /// The end of the root level.
    End,
}

/// A recorded part of a layout: the events in two flat buffers.
///
/// A tape has no container without content, so [`Tape::is_empty`] gives
/// the result of [`Doc::is_empty`] for the same document.
#[derive(Debug, Clone, Default)]
pub struct Tape {
    events: Vec<Event>,
    text: String,
    /// The indexes of the open containers.
    opens: Vec<usize>,
    /// `true` when an event opened a container, so that an append must
    /// move the indexes of the containers. Without containers an append is
    /// one copy.
    has_containers: bool,
}

impl PartialEq for Tape {
    fn eq(&self, other: &Tape) -> bool {
        self.events == other.events && self.text == other.text
    }
}

impl Tape {
    /// Returns `true` when the tape has no event, as an empty document.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Returns the number of recorded events in this tape.
    pub fn event_len(&self) -> usize {
        self.events.len()
    }

    /// Returns the byte length of the recorded text buffer.
    pub fn text_len(&self) -> usize {
        self.text.len()
    }

    /// Removes all events and keeps the memory.
    pub fn clear(&mut self) {
        self.events.clear();
        self.text.clear();
        self.opens.clear();
        self.has_containers = false;
    }

    /// Returns the bytes of memory that the tape keeps.
    pub fn capacity(&self) -> usize {
        self.events.capacity() * std::mem::size_of::<Event>()
            + self.text.capacity()
            + self.opens.capacity() * std::mem::size_of::<usize>()
    }

    /// Adds literal text, as [`Sink::text`] does.
    pub fn text(&mut self, text: &str) {
        literal_events(text, |ev| self.push(ev));
    }

    /// Adds the joined parts as one literal text, as [`Sink::text_parts`] does.
    pub fn text_parts(&mut self, parts: &[&str]) {
        parts_events(parts, |ev| self.push(ev));
    }

    /// Adds a breakable space, as [`Sink::space`] does.
    pub fn space(&mut self) {
        self.push(Ev::Break(Break::Space));
    }

    /// Adds a carriage return, as [`Sink::cr`] does.
    pub fn cr(&mut self) {
        self.push(Ev::Break(Break::Cr));
    }

    /// Adds `n` blank lines, as [`Sink::blanklines`] does.
    pub fn blanklines(&mut self, n: usize) {
        self.push(Ev::Break(Break::Blank(n)));
    }

    /// Opens an indent of `indent` spaces, as [`Sink::open_nest`] does.
    pub fn open_nest(&mut self, indent: usize) {
        spaces(indent, |prefix| self.push(Ev::Prefix(prefix)));
    }

    /// Opens a flush region, as [`Sink::open_flush`] does.
    pub fn open_flush(&mut self) {
        self.push(Ev::Flush);
    }

    /// Closes the last open container, as [`Sink::close`] does.
    pub fn close(&mut self) {
        self.push(Ev::Close);
    }

    /// Adds after-break text, as [`Sink::after_break`] does.
    pub fn after_break(&mut self, text: &str) {
        self.push(Ev::AfterBreak(text));
    }

    /// Appends the events of another tape.
    pub fn append(&mut self, other: &Tape) {
        self.extend(other);
    }

    fn push_text(&mut self, parts: &[&str], width: isize) {
        let start = self.text.len();
        for part in parts {
            self.text.push_str(part);
        }
        let len = self.text.len() - start;
        self.events.push(Event::Text { len, width });
    }

    fn push(&mut self, ev: Ev<'_>) {
        match ev {
            Ev::Text(parts, width) => self.push_text(parts, width),
            Ev::Break(kind) => self.events.push(Event::Break(kind)),
            Ev::Prefix(prefix) => {
                self.has_containers = true;
                self.text.push_str(prefix);
                self.opens.push(self.events.len());
                self.events.push(Event::Prefix {
                    len: prefix.len(),
                    end: usize::MAX,
                });
            }
            Ev::Flush => {
                self.has_containers = true;
                self.opens.push(self.events.len());
                self.events.push(Event::Flush { end: usize::MAX });
            }
            // A container without content is no item: it goes away.
            Ev::Close => match self.events.last().copied() {
                Some(Event::Prefix {
                    len,
                    end: usize::MAX,
                }) => {
                    self.text.truncate(self.text.len() - len);
                    self.events.pop();
                    self.opens.pop();
                }
                Some(Event::Flush { end: usize::MAX }) => {
                    self.events.pop();
                    self.opens.pop();
                }
                _ => {
                    let close = self.events.len();
                    if let Some(open) = self.opens.pop()
                        && let Some(Event::Prefix { end, .. } | Event::Flush { end }) =
                            self.events.get_mut(open)
                    {
                        *end = close;
                    }
                    self.events.push(Event::Close);
                }
            },
            Ev::AfterBreak(text) => {
                self.text.push_str(text);
                self.events.push(Event::AfterBreak { len: text.len() });
            }
            Ev::End => {}
        }
    }

    /// Appends the events of `other`.
    fn extend(&mut self, other: &Tape) {
        let base = self.events.len();
        self.text.push_str(&other.text);
        if !other.has_containers {
            self.events.extend_from_slice(&other.events);
            return;
        }
        self.has_containers = true;
        self.events
            .extend(other.events.iter().map(|event| match *event {
                Event::Prefix { len, end } if end != usize::MAX => Event::Prefix {
                    len,
                    end: end + base,
                },
                Event::Flush { end } if end != usize::MAX => Event::Flush { end: end + base },
                event => event,
            }));
        self.opens
            .extend(other.opens.iter().map(|open| open + base));
    }

    fn text_width(&self, index: usize) -> isize {
        match self.events.get(index) {
            Some(Event::Text { width, .. }) => *width,
            _ => 0,
        }
    }

    /// The width of the items from `index` up to the next break of the
    /// same level, as the look-ahead of a breakable space in `render`
    /// adds it up. A container is an item of width 0, so the walk skips
    /// to its close event.
    fn following(&self, mut index: usize) -> isize {
        let mut depth = 0usize;
        let mut sum = 0isize;
        while let Some(event) = self.events.get(index) {
            match *event {
                Event::Text { width, .. } if depth == 0 => sum = sum.wrapping_add(width),
                Event::Break(_) if depth == 0 => break,
                Event::Close if depth == 0 => break,
                Event::Close => depth -= 1,
                Event::Prefix { end, .. } | Event::Flush { end } => {
                    if depth == 0 && end != usize::MAX {
                        index = end;
                    } else {
                        depth += 1;
                    }
                }
                Event::Text { .. } | Event::Break(_) | Event::AfterBreak { .. } => {}
            }
            index += 1;
        }
        sum
    }

    /// Returns the number of lines of the tape rendered without wrapping,
    /// as [`Doc::height`] does.
    pub fn height(&self) -> usize {
        let mut engine = Engine::new(None, usize::MAX, None, true);
        engine.run(self);
        engine.step(Ev::End, None);
        engine.lines + 1
    }

    /// Renders the tape as plain text. A width of `None` disables line
    /// wrapping. The result is the result of [`Doc::render`].
    pub fn render(&self, width: Option<usize>) -> String {
        self.render_limited_until(width, usize::MAX, None)
            .unwrap_or_default()
    }

    /// Renders plain text within a byte limit and an optional deadline, as
    /// [`Doc::render_limited_until`] does.
    pub fn render_limited_until(
        &self,
        width: Option<usize>,
        max_bytes: usize,
        deadline: Option<Instant>,
    ) -> Option<String> {
        let mut engine = Engine::new(width, max_bytes, deadline, false);
        engine.run(self);
        engine.finish()
    }

    /// Makes the document that the events describe.
    pub fn to_doc(&self) -> Doc {
        enum Open {
            Prefix(String),
            Flush,
        }
        let mut stack: Vec<(Open, Doc)> = Vec::new();
        let mut current = Doc::default();
        let mut cursor = Cursor::default();
        for index in 0..self.events.len() {
            let start = cursor.text;
            let (ev, _) = cursor.next(self, index);
            let doc = match ev {
                None => {
                    let text = self.text.get(start..cursor.text).unwrap_or_default();
                    Doc(Node::Text(self.text_width(index), NodeText::copy(text)))
                }
                Some(Ev::Break(Break::Space)) => Doc(Node::BreakingSpace),
                Some(Ev::Break(Break::Cr)) => Doc(Node::CarriageReturn),
                Some(Ev::Break(Break::NewLine)) => Doc(Node::NewLine),
                Some(Ev::Break(Break::Blank(n))) => Doc(Node::BlankLines(n)),
                Some(Ev::Prefix(prefix)) => {
                    let outer = std::mem::take(&mut current);
                    stack.push((Open::Prefix(prefix.to_owned()), outer));
                    continue;
                }
                Some(Ev::Flush) => {
                    let outer = std::mem::take(&mut current);
                    stack.push((Open::Flush, outer));
                    continue;
                }
                Some(Ev::AfterBreak(text)) => crate::after_break(text),
                Some(Ev::Close) => {
                    let Some((open, outer)) = stack.pop() else {
                        continue;
                    };
                    let inner = std::mem::replace(&mut current, outer);
                    match open {
                        Open::Prefix(prefix) => crate::prefixed(&prefix, inner),
                        Open::Flush => crate::flush(inner),
                    }
                }
                Some(Ev::Text(..) | Ev::End) => Doc::default(),
            };
            current += doc;
        }
        while let Some((open, outer)) = stack.pop() {
            let inner = std::mem::replace(&mut current, outer);
            current += match open {
                Open::Prefix(prefix) => crate::prefixed(&prefix, inner),
                Open::Flush => crate::flush(inner),
            };
        }
        current
    }
}

/// The read position in the text buffer of a tape.
#[derive(Default)]
struct Cursor {
    text: usize,
}

impl Cursor {
    /// Returns the event at `index`. A text event gives `None` and its
    /// text as one part.
    fn next<'t>(&mut self, tape: &'t Tape, index: usize) -> (Option<Ev<'t>>, [&'t str; 1]) {
        let mut take = |len: usize| {
            let start = self.text;
            self.text += len;
            tape.text.get(start..self.text).unwrap_or_default()
        };
        match tape.events.get(index).copied() {
            Some(Event::Text { len, .. }) => (None, [take(len)]),
            Some(Event::Break(kind)) => (Some(Ev::Break(kind)), [""]),
            Some(Event::Prefix { len, .. }) => (Some(Ev::Prefix(take(len))), [""]),
            Some(Event::Flush { .. }) => (Some(Ev::Flush), [""]),
            Some(Event::Close) => (Some(Ev::Close), [""]),
            Some(Event::AfterBreak { len }) => (Some(Ev::AfterBreak(take(len))), [""]),
            None => (Some(Ev::End), [""]),
        }
    }
}

/// Sends the events of a literal text: each newline is a forced line break.
fn literal_events(text: &str, mut f: impl FnMut(Ev<'_>)) {
    if !text.contains('\n') {
        if !text.is_empty() {
            f(Ev::Text(&[text], str_length(text)));
        }
        return;
    }
    for (index, piece) in text.split('\n').enumerate() {
        if index > 0 {
            f(Ev::Break(Break::NewLine));
        }
        if !piece.is_empty() {
            f(Ev::Text(&[piece], str_length(piece)));
        }
    }
}

/// Sends the events of the joined parts as one literal text.
fn parts_events(parts: &[&str], mut f: impl FnMut(Ev<'_>)) {
    if parts.iter().any(|part| part.contains('\n')) {
        literal_events(&parts.concat(), f);
    } else if parts.iter().any(|part| !part.is_empty()) {
        f(Ev::Text(parts, parts_width(parts)));
    }
}

/// The prefix of `indent` spaces, without an allocation for a small indent.
fn spaces(indent: usize, f: impl FnOnce(&str)) {
    const SPACES: &str = "                                ";
    match SPACES.get(..indent) {
        Some(spaces) => f(spaces),
        None => f(&" ".repeat(indent)),
    }
}

/// The width of the joined parts, as `str_length` of the joined text.
fn parts_width(parts: &[&str]) -> isize {
    match parts {
        [one] => str_length(one),
        _ if parts
            .iter()
            .all(|part| part.bytes().all(|byte| matches!(byte, b' '..=b'~'))) =>
        {
            to_isize(parts.iter().map(|part| part.len()).sum())
        }
        _ => chars_length(parts.iter().flat_map(|part| part.chars())),
    }
}

/// The pending breaks of one level, joined as `normalize` joins them. The
/// joined items are in the order: a carriage return, `nl` newlines, a
/// blank line. A breakable space is only ever alone.
#[derive(Debug, Clone, Copy, Default)]
struct Run {
    space: bool,
    cr: bool,
    nl: usize,
    blank: Option<usize>,
}

impl Run {
    fn is_empty(&self) -> bool {
        !self.space && !self.cr && self.nl == 0 && self.blank.is_none()
    }

    /// Joins `next` to the last item, as `join` of the render module does.
    fn push(&mut self, next: Break) {
        if self.space {
            // A breakable space joins into any next break.
            *self = Run::default();
        }
        if let Some(m) = self.blank {
            if let Break::Blank(n) = next {
                self.blank = Some(m.max(n));
            }
            return;
        }
        match next {
            Break::Space if self.is_empty() => self.space = true,
            Break::Cr if self.is_empty() => self.cr = true,
            Break::Space | Break::Cr => {}
            Break::NewLine => self.nl += 1,
            Break::Blank(n) => {
                // A blank line takes the place of the last newline or
                // carriage return.
                if self.nl > 0 {
                    self.nl -= 1;
                } else {
                    self.cr = false;
                }
                self.blank = Some(n);
            }
        }
    }
}

/// What a level restores when it ends.
enum Restore {
    Prefix {
        len: usize,
        width: isize,
        trimmed: usize,
        owned: usize,
    },
    UsePrefix(bool),
}

/// A container that has no content yet, with the index of its event in
/// the replayed tape.
#[derive(Clone, Copy)]
enum Pending {
    /// The prefix is `pending_text[start..end]`.
    Prefix(usize, usize, usize),
    Flush(usize),
}

impl Pending {
    fn index(self) -> usize {
        match self {
            Pending::Prefix(_, _, index) | Pending::Flush(index) => index,
        }
    }
}

/// The look-ahead after a breakable space of the current level, while the
/// events arrive one by one.
#[derive(Clone, Copy)]
struct Look {
    /// The width of the items of the level after the space.
    following: isize,
    /// The containers that are open in the buffer.
    depth: usize,
    /// `true` while every buffered event is a top-level `Ev::Text`.
    all_text: bool,
    /// `true` once at least one `Ev::Text` has been buffered while `all_text`.
    has_text: bool,
}

/// What ends a look-ahead: the event that the engine executes after the
/// replay of the buffer.
#[derive(Clone, Copy)]
enum Term {
    Break(Break),
    Close,
    End,
}

impl Term {
    fn as_ev(self) -> Ev<'static> {
        match self {
            Term::Break(kind) => Ev::Break(kind),
            Term::Close => Ev::Close,
            Term::End => Ev::End,
        }
    }
}

/// A replayed tape and the position of the current event in it. In a
/// replay the look-ahead of a breakable space reads the tape.
type Source<'t> = Option<(&'t Tape, usize)>;

/// The layout state. The fields follow the state of the render module.
struct Engine {
    out: String,
    /// `true` to count the lines only, for [`Tape::height`].
    count_only: bool,
    lines: usize,
    written: usize,
    limit: usize,
    exceeded: bool,
    deadline: Option<Instant>,
    steps: usize,
    line_length: Option<isize>,
    column: isize,
    newlines: usize,
    prefix: String,
    prefix_width: isize,
    prefix_trimmed: usize,
    use_prefix: bool,
    /// The bytes of the joined prefixes, which count against the limit.
    prefix_owned: usize,
    /// The pending breaks of each open level; the first is the root.
    runs: Vec<Run>,
    restores: Vec<Restore>,
    pending: Vec<Pending>,
    pending_text: String,
    look: Option<Look>,
    /// Optimistic in-place look-ahead for a breakable space when `self.prefix`
    /// is empty and `self.column > 0`: `(space_byte_offset_in_out, following_width)`.
    /// A `' '` is already written at `space_byte_offset_in_out` followed directly
    /// by the run's text; if the run crosses `line_length`, that single byte is
    /// replaced with `'\n'` in place.
    in_place: Option<(usize, isize)>,
    /// The events of the current look-ahead.
    buffer: Tape,
    /// The event that ended the look-ahead, which follows the buffer, together
    /// with the total width when every buffered event is a top-level `Ev::Text`.
    term: Option<(Term, Option<isize>)>,
}

impl Engine {
    fn new(
        width: Option<usize>,
        max_bytes: usize,
        deadline: Option<Instant>,
        count_only: bool,
    ) -> Engine {
        Engine {
            out: String::new(),
            count_only,
            lines: 0,
            written: 0,
            limit: max_bytes,
            exceeded: false,
            deadline,
            steps: 0,
            line_length: width.map(to_isize),
            column: 0,
            newlines: 2,
            prefix: String::new(),
            prefix_width: 0,
            prefix_trimmed: 0,
            use_prefix: true,
            prefix_owned: 0,
            runs: vec![Run::default()],
            restores: Vec::new(),
            pending: Vec::new(),
            pending_text: String::new(),
            look: None,
            in_place: None,
            buffer: Tape::default(),
            term: None,
        }
    }

    fn finish(mut self) -> Option<String> {
        self.feed(Ev::End);
        (!self.exceeded).then_some(self.out)
    }

    /// Takes in the events of a tape one by one.
    fn append(&mut self, tape: &Tape) {
        if !tape.has_containers {
            let events = &tape.events;
            let mut text_pos = 0usize;
            let mut idx = 0usize;
            while idx < events.len() {
                if self.exceeded {
                    return;
                }
                match events[idx] {
                    Event::Text { len, width } => {
                        let s = tape.text.get(text_pos..text_pos + len).unwrap_or("");
                        text_pos += len;
                        if matches!(events.get(idx + 1), Some(Event::Break(Break::Space))) {
                            self.feed_word_space(s, width);
                            idx += 2;
                            continue;
                        }
                        self.feed_text_one(s, width);
                    }
                    Event::Break(Break::Space) => self.feed_space(),
                    Event::Break(kind) => self.feed_break(kind),
                    Event::AfterBreak { len } => {
                        let s = tape.text.get(text_pos..text_pos + len).unwrap_or("");
                        text_pos += len;
                        self.feed(Ev::AfterBreak(s));
                    }
                    _ => {}
                }
                idx += 1;
            }
            return;
        }
        let mut cursor = Cursor::default();
        for index in 0..tape.events.len() {
            if self.exceeded {
                return;
            }
            match cursor.next(tape, index) {
                (Some(ev), _) => self.feed(ev),
                (None, parts) => self.feed(Ev::Text(&parts, tape.text_width(index))),
            }
        }
    }

    /// Lays out a whole tape. Each look-ahead reads the tape, so nothing
    /// goes to the buffer.
    fn run(&mut self, tape: &Tape) {
        let mut cursor = Cursor::default();
        for index in 0..tape.events.len() {
            if self.exceeded {
                return;
            }
            let source = Some((tape, index));
            match cursor.next(tape, index) {
                (Some(ev), _) => self.step(ev, source),
                (None, parts) => self.step(Ev::Text(&parts, tape.text_width(index)), source),
            }
        }
    }

    /// Takes in one event. When the event ends a look-ahead, lays out the
    /// buffer and then the event.
    fn feed(&mut self, ev: Ev<'_>) {
        self.step(ev, None);
        if let Some((term, fast_width)) = self.term.take() {
            if let Some(width) = fast_width
                && !self.exceeded
                && self.deadline.is_none()
                && !self.count_only
            {
                self.flush_buffer_text(width);
                self.buffer.events.clear();
            } else {
                if let Some(width) = fast_width
                    && self.buffer.events.is_empty()
                {
                    let len = self.buffer.text.len();
                    self.buffer.events.push(Event::Text { len, width });
                }
                let mut tape = std::mem::take(&mut self.buffer);
                self.run(&tape);
                tape.clear();
                self.buffer = tape;
            }
            self.step(term.as_ev(), None);
        }
    }

    #[inline(always)]
    fn commit_in_place(&mut self) {
        if let Some((_, following)) = self.in_place.take() {
            self.column = self.column.wrapping_add(1).wrapping_add(following);
            self.newlines = 0;
        }
    }

    #[cold]
    #[inline(never)]
    fn materialize_in_place(&mut self) {
        if let Some((space_pos, following)) = self.in_place.take() {
            let text_start = space_pos + 1;
            if let Some(tail) = self.out.get(text_start..) {
                self.buffer.text.push_str(tail);
            }
            let removed = self.out.len() - space_pos;
            self.out.truncate(space_pos);
            self.written -= removed;
            self.look = Some(Look {
                following,
                depth: 0,
                all_text: true,
                has_text: true,
            });
        }
    }

    #[inline(always)]
    fn flush_simple_run(&mut self, run: &mut Run) -> bool {
        if run.cr && run.nl == 0 && run.blank.is_none() {
            run.cr = false;
            if self.newlines == 0 {
                self.newline();
            }
        } else if !run.cr && run.nl == 1 && run.blank.is_none() {
            run.nl = 0;
            self.newline();
        } else {
            let taken = std::mem::take(run);
            self.execute(taken, false);
        }
        !self.exceeded
    }

    /// Fast path for a single-slice text event when live layout has no
    /// deadline, no count-only mode, and no pending containers.
    fn feed_text_one(&mut self, text: &str, width: isize) {
        self.feed_text_payload(SingleText(text), width);
    }

    /// Fast path for a multi-slice text event without newlines.
    fn feed_text_parts(&mut self, parts: &[&str], total_len: usize, width: isize) {
        self.feed_text_payload(MultiText(parts, total_len), width);
    }

    /// Shared monomorphized fast path for single- or multi-slice text events.
    #[inline(always)]
    fn feed_text_payload<P: TextPayload>(&mut self, payload: P, width: isize) {
        let total_len = payload.len();
        if self.exceeded || self.deadline.is_some() || self.count_only || !self.pending.is_empty() {
            payload.feed_ev(self, width);
            return;
        }
        if let Some((space_pos, following)) = self.in_place {
            if width > 1_000_000 || following > 1_000_000 {
                self.materialize_in_place();
                payload.feed_ev(self, width);
                return;
            }
            if !self.fits(total_len) {
                self.in_place = None;
                return;
            }
            payload.push_to(&mut self.out);
            self.written += total_len;
            let new_following = following.wrapping_add(width);
            if let Some(limit) = self.line_length
                && width >= 0
                && new_following >= 0
                && self.column.wrapping_add(1).wrapping_add(new_following) > limit
            {
                self.out.replace_range(space_pos..space_pos + 1, "\n");
                self.column = new_following;
                self.newlines = 0;
                self.in_place = None;
            } else {
                self.in_place = Some((space_pos, new_following));
            }
            return;
        }
        if let Some(look) = &mut self.look {
            if look.depth == 0 && look.all_text {
                look.following = look.following.wrapping_add(width);
                look.has_text = true;
                payload.push_to(&mut self.buffer.text);
                return;
            }
            payload.feed_ev(self, width);
            return;
        }
        let Some(run) = self.runs.last_mut() else {
            return;
        };
        if run.space {
            run.space = false;
            if let Some(limit) = self.line_length {
                if self.prefix.is_empty() && self.column > 0 && (0..=1_000_000).contains(&width) {
                    if self.column.wrapping_add(1).wrapping_add(width) > limit {
                        self.newline();
                        if !self.exceeded {
                            self.write_payload_direct(payload, width);
                        }
                    } else {
                        let total = 1usize.saturating_add(total_len);
                        if !self.fits(total) {
                            return;
                        }
                        let space_pos = self.out.len();
                        self.out.push(' ');
                        payload.push_to(&mut self.out);
                        self.written += total;
                        self.in_place = Some((space_pos, width));
                    }
                    return;
                }
                self.look = Some(Look {
                    following: width,
                    depth: 0,
                    all_text: true,
                    has_text: true,
                });
                payload.push_to(&mut self.buffer.text);
                return;
            }
            if self.column > 0 {
                let total = 1usize.saturating_add(total_len);
                if !self.fits(total) {
                    return;
                }
                self.out.push(' ');
                payload.push_to(&mut self.out);
                self.written += total;
                self.column = self.column.wrapping_add(1).wrapping_add(width);
                self.newlines = 0;
                return;
            }
        } else if !run.is_empty() {
            let mut taken = std::mem::take(run);
            if !self.flush_simple_run(&mut taken) {
                return;
            }
        }
        self.write_payload_direct(payload, width);
    }

    #[inline(always)]
    fn write_payload_direct<P: TextPayload>(&mut self, payload: P, width: isize) {
        let len = payload.len();
        let prefix_len = if self.column == 0 && self.use_prefix {
            self.prefix.len()
        } else {
            0
        };
        if !self.fits(prefix_len.saturating_add(len)) {
            return;
        }
        if self.column == 0 && prefix_len != 0 {
            self.out.push_str(&self.prefix);
            self.written += prefix_len;
            self.column = self.prefix_width.wrapping_add(width);
        } else {
            self.column = self.column.wrapping_add(width);
        }
        payload.push_to(&mut self.out);
        self.written += len;
        self.newlines = 0;
    }

    /// Fast path for a single text slice immediately followed by a breakable
    /// space (`text_sized` + `space`). Avoids buffering the word into
    /// `self.buffer.text` and copying it back out on the very next space.
    fn feed_word_space(&mut self, text: &str, width: isize) {
        if !self.exceeded
            && self.deadline.is_none()
            && !self.count_only
            && self.pending.is_empty()
            && self.look.is_none()
        {
            if let Some((space_pos, following)) = self.in_place.take() {
                if !self.fits(text.len()) {
                    return;
                }
                self.out.push_str(text);
                self.written += text.len();
                let new_following = following.wrapping_add(width);
                if self.line_length.is_some_and(|limit| {
                    self.column.wrapping_add(1).wrapping_add(new_following) > limit
                }) {
                    self.out.replace_range(space_pos..space_pos + 1, "\n");
                    self.column = new_following;
                } else {
                    self.column = self.column.wrapping_add(1).wrapping_add(new_following);
                }
                self.newlines = 0;
                if let Some(run) = self.runs.last_mut() {
                    run.space = true;
                }
                return;
            }
            if let Some(run) = self.runs.last_mut() {
                if run.space {
                    if self.line_length.is_some_and(|limit| {
                        self.column.wrapping_add(1).wrapping_add(width) > limit
                    }) {
                        run.space = false;
                        self.newline();
                    } else if self.column > 0 {
                        let total = 1usize.saturating_add(text.len());
                        if !self.fits(total) {
                            return;
                        }
                        self.out.push(' ');
                        self.out.push_str(text);
                        self.written += total;
                        self.column = self.column.wrapping_add(1).wrapping_add(width);
                        self.newlines = 0;
                        // `run.space` stays `true`.
                        return;
                    } else {
                        run.space = false;
                    }
                } else if !run.is_empty() {
                    let mut taken = std::mem::take(run);
                    if !self.flush_simple_run(&mut taken) {
                        return;
                    }
                }
                if !self.exceeded {
                    self.write_text_direct(text, width);
                    if !self.exceeded
                        && let Some(run) = self.runs.last_mut()
                    {
                        run.space = true;
                    }
                }
                return;
            }
        }
        self.feed_text_one(text, width);
        self.feed_space();
    }

    /// Fast path for a non-space break (`cr`, `newline`, `blankline`).
    fn feed_break(&mut self, kind: Break) {
        if self.exceeded
            || self.deadline.is_some()
            || self.count_only
            || !self.pending.is_empty()
            || self.look.is_some()
        {
            self.feed(Ev::Break(kind));
            return;
        }
        self.commit_in_place();
        if let Some(run) = self.runs.last_mut() {
            run.push(kind);
        }
    }

    /// Fast path for a breakable space.
    fn feed_space(&mut self) {
        if self.exceeded || self.deadline.is_some() || self.count_only || !self.pending.is_empty() {
            self.feed(Ev::Break(Break::Space));
            return;
        }
        if self.in_place.is_some() {
            self.commit_in_place();
            if let Some(run) = self.runs.last_mut() {
                run.push(Break::Space);
            }
            return;
        }
        if let Some(look) = self.look {
            if look.depth == 0 && look.all_text {
                self.look = None;
                let following = look.following;
                match self.line_length {
                    Some(limit) if self.column.wrapping_add(1).wrapping_add(following) > limit => {
                        self.newline();
                    }
                    _ => {
                        if self.column > 0 {
                            if !self.fits(1) {
                                self.buffer.text.clear();
                                return;
                            }
                            self.out.push(' ');
                            self.written += 1;
                            self.column = self.column.wrapping_add(1);
                            self.newlines = 0;
                        }
                    }
                }
                if !self.exceeded {
                    if look.has_text {
                        self.flush_buffer_text(following);
                    } else {
                        self.buffer.text.clear();
                    }
                    if !self.exceeded
                        && let Some(run) = self.runs.last_mut()
                    {
                        run.push(Break::Space);
                    }
                } else {
                    self.buffer.text.clear();
                }
                return;
            }
            self.feed(Ev::Break(Break::Space));
            return;
        }
        if let Some(run) = self.runs.last_mut() {
            run.push(Break::Space);
        }
    }

    #[inline]
    fn write_text_direct(&mut self, text: &str, width: isize) {
        let prefix_len = if self.column == 0 && self.use_prefix {
            self.prefix.len()
        } else {
            0
        };
        let len = text.len();
        if !self.fits(prefix_len.saturating_add(len)) {
            return;
        }
        if self.column == 0 && prefix_len != 0 {
            self.out.push_str(&self.prefix);
            self.written += prefix_len;
            self.column = self.prefix_width.wrapping_add(width);
        } else {
            self.column = self.column.wrapping_add(width);
        }
        self.out.push_str(text);
        self.written += len;
        self.newlines = 0;
    }

    #[inline]
    fn flush_buffer_text(&mut self, width: isize) {
        let prefix_len = if self.column == 0 && self.use_prefix {
            self.prefix.len()
        } else {
            0
        };
        let len = self.buffer.text.len();
        if !self.fits(prefix_len.saturating_add(len)) {
            self.buffer.text.clear();
            return;
        }
        if self.column == 0 && prefix_len != 0 {
            self.out.push_str(&self.prefix);
            self.written += prefix_len;
            self.column = self.prefix_width.wrapping_add(width);
        } else {
            self.column = self.column.wrapping_add(width);
        }
        self.out.push_str(&self.buffer.text);
        self.written += len;
        self.buffer.text.clear();
        self.newlines = 0;
    }

    fn expired(&mut self) -> bool {
        self.deadline.is_some_and(|deadline| {
            self.steps = self.steps.wrapping_add(1);
            self.steps % 256 == 1 && Instant::now() >= deadline
        })
    }

    /// Executes or buffers one event.
    fn step(&mut self, ev: Ev<'_>, source: Source<'_>) {
        if self.exceeded {
            return;
        }
        if self.expired() {
            self.exceeded = true;
            return;
        }
        if self.in_place.is_some() {
            match ev {
                Ev::Break(_) | Ev::Close | Ev::End => self.commit_in_place(),
                Ev::Text(..) | Ev::Prefix(_) | Ev::Flush | Ev::AfterBreak(_) => {
                    self.materialize_in_place();
                }
            }
        }
        if self.look.is_some() {
            self.buffered(ev);
            return;
        }
        let index = source.map_or(usize::MAX, |(_, index)| index);
        match ev {
            Ev::Prefix(prefix) => {
                let start = self.pending_text.len();
                self.pending_text.push_str(prefix);
                self.pending
                    .push(Pending::Prefix(start, self.pending_text.len(), index));
            }
            Ev::Flush => self.pending.push(Pending::Flush(index)),
            // Empty after-break text is no item.
            Ev::AfterBreak("") => {}
            Ev::Close => match self.pending.pop() {
                Some(Pending::Prefix(start, _, _)) => self.pending_text.truncate(start),
                Some(Pending::Flush(_)) => {}
                None => self.close_level(),
            },
            Ev::End => {
                let run = self.runs.pop().unwrap_or_default();
                self.execute(run, true);
            }
            Ev::Text(..) | Ev::Break(_) | Ev::AfterBreak(_) => {
                self.open_pending(source.map(|(tape, _)| tape));
                if self.look.is_some() {
                    self.buffered(ev);
                    return;
                }
                match ev {
                    Ev::Break(kind) => {
                        if let Some(run) = self.runs.last_mut() {
                            run.push(kind);
                        }
                    }
                    Ev::Text(parts, width) => {
                        self.item_start(source);
                        if self.look.is_some() {
                            self.buffered(ev);
                            return;
                        }
                        self.out_text(width, parts);
                    }
                    Ev::AfterBreak(text) => {
                        self.item_start(source);
                        if self.look.is_some() {
                            self.buffered(ev);
                            return;
                        }
                        self.after_break(text);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Keeps an event of a look-ahead. An event that ends the look-ahead
    /// decides the breakable space and becomes the pending terminator.
    fn buffered(&mut self, ev: Ev<'_>) {
        let Some(look) = self.look.as_mut() else {
            return;
        };
        let was_all_text = look.all_text;
        let prev_following = look.following;
        let had_text = look.has_text;
        let term = match ev {
            Ev::Prefix(_) | Ev::Flush => {
                look.depth += 1;
                look.all_text = false;
                None
            }
            Ev::Close if look.depth > 0 => {
                look.depth -= 1;
                look.all_text = false;
                None
            }
            Ev::Close => Some(Term::Close),
            Ev::End => Some(Term::End),
            Ev::Break(kind) if look.depth == 0 => Some(Term::Break(kind)),
            Ev::Text(_, width) if look.depth == 0 => {
                look.following = look.following.wrapping_add(width);
                look.has_text = true;
                None
            }
            Ev::Text(..) | Ev::Break(_) | Ev::AfterBreak(_) => {
                look.all_text = false;
                None
            }
        };
        let now_all_text = look.all_text;
        match term {
            None => {
                if now_all_text && self.deadline.is_none() && !self.count_only {
                    if let Ev::Text(parts, _) = ev {
                        for part in parts {
                            self.buffer.text.push_str(part);
                        }
                    }
                } else {
                    if was_all_text && !now_all_text && had_text && self.buffer.events.is_empty() {
                        let len = self.buffer.text.len();
                        self.buffer.events.push(Event::Text {
                            len,
                            width: prev_following,
                        });
                    }
                    self.buffer.push(ev);
                }
            }
            Some(term) => {
                let (following, fast_width) = match self.look.take() {
                    Some(look) => (
                        look.following,
                        (look.all_text && (look.has_text || !self.buffer.events.is_empty()))
                            .then_some(look.following),
                    ),
                    None => (0, None),
                };
                self.space(following);
                self.term = Some((term, fast_width));
            }
        }
    }

    /// Lays out a breakable space before items of width `following`.
    fn space(&mut self, following: isize) {
        match self.line_length {
            Some(limit) if self.column.wrapping_add(1).wrapping_add(following) > limit => {
                self.newline();
            }
            _ => {
                if self.column > 0 {
                    self.out_text(1, &[" "]);
                }
            }
        }
    }

    /// Opens the containers that wait for content. Each container is an
    /// item of its parent level.
    fn open_pending(&mut self, tape: Option<&Tape>) {
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        for (index, open) in pending.iter().enumerate() {
            self.item_start(tape.map(|tape| (tape, open.index())));
            if self.look.is_some() {
                // The look-ahead keeps the containers in its buffer.
                for open in &pending[index..] {
                    if let Some(look) = self.look.as_mut() {
                        look.depth += 1;
                        look.all_text = false;
                    }
                    match *open {
                        Pending::Prefix(start, end, _) => {
                            let prefix = self.pending_text.get(start..end).unwrap_or_default();
                            self.buffer.push(Ev::Prefix(prefix));
                        }
                        Pending::Flush(_) => self.buffer.push(Ev::Flush),
                    }
                }
                break;
            }
            match *open {
                Pending::Prefix(start, end, _) => {
                    let text = std::mem::take(&mut self.pending_text);
                    self.open_prefix(text.get(start..end).unwrap_or_default());
                    self.pending_text = text;
                }
                Pending::Flush(_) => {
                    self.restores.push(Restore::UsePrefix(self.use_prefix));
                    self.use_prefix = false;
                    self.runs.push(Run::default());
                }
            }
            if self.exceeded {
                break;
            }
        }
        self.pending = pending;
        self.pending.clear();
        self.pending_text.clear();
    }

    fn open_prefix(&mut self, prefix: &str) {
        let joined = !self.prefix.is_empty();
        if joined {
            let len = self.prefix.len().saturating_add(prefix.len());
            if !self.fits(self.prefix_owned.saturating_add(len)) {
                return;
            }
        }
        self.restores.push(Restore::Prefix {
            len: self.prefix.len(),
            width: self.prefix_width,
            trimmed: self.prefix_trimmed,
            owned: if joined {
                self.prefix.len() + prefix.len()
            } else {
                0
            },
        });
        self.prefix.push_str(prefix);
        if joined {
            self.prefix_owned += self.prefix.len();
        }
        self.prefix_width = str_length(&self.prefix);
        self.prefix_trimmed = self.prefix.trim_end_matches(is_space).len();
        self.runs.push(Run::default());
    }

    fn close_level(&mut self) {
        let run = self.runs.pop().unwrap_or_default();
        self.execute(run, true);
        match self.restores.pop() {
            Some(Restore::Prefix {
                len,
                width,
                trimmed,
                owned,
            }) => {
                self.prefix.truncate(len);
                self.prefix_width = width;
                self.prefix_trimmed = trimmed;
                self.prefix_owned -= owned;
            }
            Some(Restore::UsePrefix(use_prefix)) => self.use_prefix = use_prefix,
            None => {}
        }
    }

    /// Executes the pending breaks of the current level before an item at
    /// `source`. A breakable space with a line width reads the items after
    /// it in the replayed tape, or starts a look-ahead.
    fn item_start(&mut self, source: Source<'_>) {
        let Some(run) = self.runs.last_mut() else {
            return;
        };
        let run = std::mem::take(run);
        if run.space {
            match (self.line_length, source) {
                (Some(_), Some((tape, index))) => self.space(tape.following(index)),
                (Some(_), None) => {
                    self.look = Some(Look {
                        following: 0,
                        depth: 0,
                        all_text: true,
                        has_text: false,
                    });
                }
                (None, _) => self.space(0),
            }
        } else if !run.is_empty() {
            self.execute(run, false);
        }
    }
    /// Executes joined breaks. At the end of a level the last break is a
    /// carriage return and a breakable space goes away, as in `normalize`.
    fn execute(&mut self, run: Run, at_end: bool) {
        let Run {
            cr,
            mut nl,
            mut blank,
            ..
        } = run;
        let mut tail_cr = false;
        if at_end {
            if blank.is_some() {
                blank = None;
                tail_cr = true;
            } else if nl > 0 {
                nl -= 1;
                tail_cr = true;
            }
        }
        if cr && self.newlines == 0 {
            self.newline();
        }
        for _ in 0..nl {
            if self.exceeded {
                return;
            }
            self.newline();
        }
        if let Some(num) = blank {
            let num = to_isize(num);
            let newlines = to_isize(self.newlines);
            if newlines <= num {
                let count = 1isize.wrapping_add(num).wrapping_sub(newlines);
                for _ in 0..count {
                    if self.exceeded {
                        return;
                    }
                    self.newline();
                }
            }
        }
        if tail_cr && self.newlines == 0 {
            self.newline();
        }
    }

    fn fits(&mut self, bytes: usize) -> bool {
        if bytes > self.limit.saturating_sub(self.written) {
            self.exceeded = true;
        }
        !self.exceeded
    }

    fn emit(&mut self, text: &str) {
        if self.exceeded {
            return;
        }
        if text.len() > self.limit.saturating_sub(self.written) {
            self.exceeded = true;
            return;
        }
        self.written += text.len();
        if self.count_only {
            self.lines += text.bytes().filter(|&byte| byte == b'\n').count();
        } else {
            self.out.push_str(text);
        }
    }

    fn newline(&mut self) {
        if self.column == 0 && self.use_prefix && !self.prefix.is_empty() {
            let len = self.prefix_trimmed;
            if !self.fits(len.saturating_add(1)) {
                return;
            }
            let prefix = std::mem::take(&mut self.prefix);
            self.emit(prefix.get(..len).unwrap_or_default());
            self.prefix = prefix;
        }
        self.emit("\n");
        self.column = 0;
        self.newlines += 1;
    }

    fn out_text(&mut self, width: isize, parts: &[&str]) {
        let prefix_len = if self.column == 0 && self.use_prefix {
            self.prefix.len()
        } else {
            0
        };
        let len = parts
            .iter()
            .fold(0usize, |sum, part| sum.saturating_add(part.len()));
        if !self.fits(prefix_len.saturating_add(len)) {
            return;
        }
        if self.column == 0 && prefix_len != 0 {
            let prefix = std::mem::take(&mut self.prefix);
            self.emit(&prefix);
            self.prefix = prefix;
            self.column = self.prefix_width.wrapping_add(width);
        } else {
            self.column = self.column.wrapping_add(width);
        }
        for part in parts {
            self.emit(part);
        }
        self.newlines = 0;
    }

    fn after_break(&mut self, text: &str) {
        if self.newlines == 0 {
            return;
        }
        for (index, piece) in text.split('\n').enumerate() {
            if index > 0 {
                self.newline();
            }
            if !piece.is_empty() {
                self.out_text(str_length(piece), &[piece]);
            }
        }
    }
}

/// Where the events of a sink go.
enum Base {
    Layout(Box<Engine>),
    Tape(Tape),
}

/// An event deferred by [`Sink::defer_cr`] until real content arrives.
#[derive(Debug, Clone)]
enum Deferred {
    Cr(u64),
    Prefix(String),
    Flush,
}

/// A deferred [`Sink::cr`] scope returned by [`Sink::defer_cr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredCr {
    mark: Mark,
    id: u64,
}

/// The output of a writer: a layout engine that writes plain text at once,
/// or a recorder. A writer can record a part of its output with
/// [`Sink::begin`] and [`Sink::end`] and replay it with [`Sink::append`].
pub struct Sink {
    base: Base,
    /// Deferred `cr` and container opens for `base`.
    base_deferred: Vec<Deferred>,
    /// The open recordings, each with the count of events at its start and its
    /// own deferred events; the last one takes the events.
    stack: Vec<(Tape, usize, Vec<Deferred>)>,
    pool: Vec<Tape>,
    /// The number of content events in the current target, for
    /// [`Sink::mark`]. The events of a recording count only when the
    /// recording is appended.
    count: usize,
    /// Monotonic identifier for active [`Deferred::Cr`] entries.
    next_defer_id: u64,
}

/// A position in the events of a sink. See [`Sink::wrote_since`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark(usize);

impl Sink {
    /// Makes a sink that lays text out at `width`, or without wrapping for
    /// `None`, up to `max_bytes` bytes of output.
    pub fn new(width: Option<usize>, max_bytes: usize) -> Sink {
        Sink::with_deadline(width, max_bytes, None)
    }

    /// Makes a sink as [`Sink::new`] does, which also stops at the deadline.
    pub fn with_deadline(
        width: Option<usize>,
        max_bytes: usize,
        deadline: Option<Instant>,
    ) -> Sink {
        Sink {
            base: Base::Layout(Box::new(Engine::new(width, max_bytes, deadline, false))),
            base_deferred: Vec::new(),
            stack: Vec::new(),
            pool: Vec::new(),
            count: 0,
            next_defer_id: 0,
        }
    }

    /// Reserves capacity for at least `additional` more output bytes in the
    /// underlying layout buffer or tape text buffer.
    pub fn reserve(&mut self, additional: usize) {
        match &mut self.base {
            Base::Layout(engine) => engine.out.reserve(additional),
            Base::Tape(tape) => tape.text.reserve(additional),
        }
    }

    /// Makes a sink that records each event in a tape.
    pub fn recorder() -> Sink {
        Sink {
            base: Base::Tape(Tape::default()),
            base_deferred: Vec::new(),
            stack: Vec::new(),
            pool: Vec::new(),
            count: 0,
            next_defer_id: 0,
        }
    }

    fn current_deferred_mut(&mut self) -> &mut Vec<Deferred> {
        match self.stack.last_mut() {
            Some((_, _, deferred)) => deferred,
            None => &mut self.base_deferred,
        }
    }

    fn has_deferred(&self) -> bool {
        match self.stack.last() {
            Some((_, _, deferred)) => !deferred.is_empty(),
            None => !self.base_deferred.is_empty(),
        }
    }

    fn emit_raw(&mut self, ev: Ev<'_>) {
        if matches!(ev, Ev::Text(..) | Ev::Break(_) | Ev::AfterBreak(_)) {
            self.count += 1;
        }
        if let Some((tape, _, _)) = self.stack.last_mut() {
            tape.push(ev);
            return;
        }
        match &mut self.base {
            Base::Layout(engine) => engine.feed(ev),
            Base::Tape(tape) => tape.push(ev),
        }
    }

    fn flush_deferred(&mut self) {
        let mut deferred = match self.stack.last_mut() {
            Some((_, _, d)) => {
                if d.is_empty() {
                    return;
                }
                std::mem::take(d)
            }
            None => {
                if self.base_deferred.is_empty() {
                    return;
                }
                std::mem::take(&mut self.base_deferred)
            }
        };
        for item in deferred.drain(..) {
            match item {
                Deferred::Cr(_) => self.emit_raw(Ev::Break(Break::Cr)),
                Deferred::Prefix(prefix) => self.emit_raw(Ev::Prefix(&prefix)),
                Deferred::Flush => self.emit_raw(Ev::Flush),
            }
        }
        *self.current_deferred_mut() = deferred;
    }

    fn ev(&mut self, ev: Ev<'_>) {
        if self.has_deferred() {
            match ev {
                Ev::Prefix(prefix) => {
                    self.current_deferred_mut()
                        .push(Deferred::Prefix(prefix.to_owned()));
                    return;
                }
                Ev::Flush => {
                    self.current_deferred_mut().push(Deferred::Flush);
                    return;
                }
                Ev::Close => {
                    let deferred = self.current_deferred_mut();
                    if let Some(pos) = deferred
                        .iter()
                        .rposition(|item| matches!(item, Deferred::Prefix(_) | Deferred::Flush))
                    {
                        deferred.remove(pos);
                        return;
                    }
                    self.emit_raw(Ev::Close);
                    return;
                }
                Ev::Text(..) | Ev::Break(_) | Ev::AfterBreak(_) => {
                    self.flush_deferred();
                }
                Ev::End => {}
            }
        }
        self.emit_raw(ev);
    }

    /// Adds literal text. Each newline in the text is a forced line break,
    /// and spaces are not breakable, as in [`crate::literal`].
    pub fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if text == "\n" {
            self.newline();
            return;
        }
        let bytes = text.as_bytes();
        let mut all_printable = true;
        let mut last_nl: Option<usize> = None;
        for (idx, &b) in bytes.iter().enumerate() {
            if !(0x20..=0x7e).contains(&b) {
                if b == b'\n' {
                    last_nl = Some(idx);
                } else {
                    all_printable = false;
                }
            }
        }
        if let Some(last_nl_pos) = last_nl {
            if all_printable
                && bytes[0] != b'\n'
                && bytes[bytes.len() - 1] != b'\n'
                && self.stack.is_empty()
                && self.base_deferred.is_empty()
                && let Base::Layout(engine) = &mut self.base
                && !engine.exceeded
                && engine.deadline.is_none()
                && !engine.count_only
                && engine.pending.is_empty()
                && engine.look.is_none()
                && engine.in_place.is_none()
                && engine.prefix.is_empty()
                && engine.runs.last().is_some_and(|r| !r.space)
            {
                if let Some(run) = engine.runs.last_mut()
                    && !run.is_empty()
                {
                    let mut taken = std::mem::take(run);
                    if !engine.flush_simple_run(&mut taken) {
                        return;
                    }
                }
                if !engine.exceeded && engine.written.saturating_add(text.len()) <= engine.limit {
                    engine.out.push_str(text);
                    engine.written += text.len();
                    engine.column = to_isize(bytes.len() - last_nl_pos - 1);
                    engine.newlines = 0;
                    self.count += 1;
                    return;
                }
            }
            literal_events(text, |ev| self.ev(ev));
            return;
        }
        let width = if all_printable {
            to_isize(text.len())
        } else {
            str_length(text)
        };
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_text_one(text, width);
            return;
        }
        self.ev(Ev::Text(&[text], width));
    }

    /// Writes pre-validated printable ASCII text (every byte is in
    /// `0x20..=0x7e` or `b'\n'`) whose final line after the last `'\n'` has
    /// `last_line_len` bytes, without rescanning the text.
    ///
    /// Falls back to [`Sink::text`] if the sink is recording, has deferred
    /// breaks, active prefixes, or pending spaces/look-ahead.
    pub fn text_ascii_multiline(&mut self, text: &str, last_line_len: usize) {
        if text.is_empty() {
            return;
        }
        let bytes = text.as_bytes();
        if bytes[0] != b'\n'
            && bytes[bytes.len() - 1] != b'\n'
            && self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
            && !engine.exceeded
            && engine.deadline.is_none()
            && !engine.count_only
            && engine.pending.is_empty()
            && engine.look.is_none()
            && engine.in_place.is_none()
            && engine.prefix.is_empty()
            && engine.runs.last().is_some_and(|r| !r.space)
        {
            if let Some(run) = engine.runs.last_mut()
                && !run.is_empty()
            {
                let mut taken = std::mem::take(run);
                if !engine.flush_simple_run(&mut taken) {
                    return;
                }
            }
            if !engine.exceeded && engine.written.saturating_add(text.len()) <= engine.limit {
                engine.out.push_str(text);
                engine.written += text.len();
                engine.column = to_isize(last_line_len);
                engine.newlines = 0;
                self.count += 1;
                return;
            }
        }
        self.text(text);
    }

    /// Opens a register-local fast writer for runs of plain printable ASCII
    /// words and breakable spaces when the sink has no active prefix,
    /// look-ahead buffer, deferred breaks, or deadline.
    #[inline]
    pub fn try_fast_line(&mut self) -> Option<FastLine<'_>> {
        if !self.stack.is_empty() || !self.base_deferred.is_empty() {
            return None;
        }
        let Base::Layout(engine) = &mut self.base else {
            return None;
        };
        if engine.exceeded
            || engine.deadline.is_some()
            || engine.count_only
            || !engine.pending.is_empty()
            || engine.look.is_some()
            || engine
                .in_place
                .is_some_and(|(_, following)| !(0..=1_000_000).contains(&following))
            || !engine.prefix.is_empty()
            || engine.runs.len() != 1
            || engine.column < 0
            || engine.column > 1_000_000
        {
            return None;
        }
        let run = engine.runs[0];
        if run.cr || run.nl != 0 || run.blank.is_some() {
            return None;
        }
        let col = engine.column;
        let limit = engine.line_length.unwrap_or(isize::MAX);
        let max_left = engine.limit.saturating_sub(engine.written);
        let in_place = engine.in_place;
        Some(FastLine {
            engine,
            count: &mut self.count,
            col,
            limit,
            pending_space: run.space,
            orig_pending_space: run.space,
            in_place,
            max_left,
            written_delta: 0,
        })
    }

    /// Adds the joined parts as one literal text, as
    /// [`Doc::literal_parts`] does.
    pub fn text_parts(&mut self, parts: &[&str]) {
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            let mut total_len = 0usize;
            let mut all_printable = true;
            let mut has_newline = false;
            for part in parts {
                total_len += part.len();
                for &b in part.as_bytes() {
                    if !(0x20..=0x7e).contains(&b) {
                        all_printable = false;
                        if b == b'\n' {
                            has_newline = true;
                            break;
                        }
                    }
                }
                if has_newline {
                    break;
                }
            }
            if !has_newline {
                if total_len > 0 {
                    let width = if all_printable {
                        to_isize(total_len)
                    } else {
                        parts_width(parts)
                    };
                    self.count += 1;
                    engine.feed_text_parts(parts, total_len, width);
                }
                return;
            }
        }
        parts_events(parts, |ev| self.ev(ev));
    }

    /// Adds text parts without newlines whose total byte length and display
    /// width are already known (e.g. printable ASCII HTML tags and attributes).
    #[inline]
    pub fn text_parts_sized(&mut self, parts: &[&str], total_len: usize, width: usize) {
        let width = to_isize(width);
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_text_parts(parts, total_len, width);
            return;
        }
        if let Some((tape, _, deferred)) = self.stack.last_mut()
            && deferred.is_empty()
        {
            self.count += 1;
            for part in parts {
                tape.text.push_str(part);
            }
            tape.events.push(Event::Text {
                len: total_len,
                width,
            });
            return;
        }
        self.ev(Ev::Text(parts, width));
    }

    /// Adds text without newlines with the given width, as a text that
    /// [`Doc::map_text`] changed keeps the width of the old text. The text
    /// can be empty: an empty text with a width still moves the column.
    #[inline]
    pub fn text_sized(&mut self, text: &str, width: usize) {
        let width = to_isize(width);
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_text_one(text, width);
            return;
        }
        if let Some((tape, _, deferred)) = self.stack.last_mut()
            && deferred.is_empty()
        {
            self.count += 1;
            tape.text.push_str(text);
            tape.events.push(Event::Text {
                len: text.len(),
                width,
            });
            return;
        }
        self.ev(Ev::Text(&[text], width));
    }

    /// Adds text without newlines with the given width followed immediately by
    /// a breakable space, equivalent to calling [`Sink::text_sized`] and then
    /// [`Sink::space`].
    #[inline]
    pub fn text_sized_space(&mut self, text: &str, width: usize) {
        let width = to_isize(width);
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 2;
            engine.feed_word_space(text, width);
            return;
        }
        if let Some((tape, _, deferred)) = self.stack.last_mut()
            && deferred.is_empty()
        {
            self.count += 2;
            tape.text.push_str(text);
            tape.events.push(Event::Text {
                len: text.len(),
                width,
            });
            tape.events.push(Event::Break(Break::Space));
            return;
        }
        self.ev(Ev::Text(&[text], width));
        self.ev(Ev::Break(Break::Space));
    }

    /// Adds a breakable space, as [`crate::space`] does.
    #[inline]
    pub fn space(&mut self) {
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_space();
            return;
        }
        if let Some((tape, _, deferred)) = self.stack.last_mut()
            && deferred.is_empty()
        {
            self.count += 1;
            tape.events.push(Event::Break(Break::Space));
            return;
        }
        self.ev(Ev::Break(Break::Space));
    }

    /// Adds a line break that has no effect at the start of a line, as
    /// [`crate::cr`] does.
    #[inline]
    pub fn cr(&mut self) {
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_break(Break::Cr);
            return;
        }
        self.ev(Ev::Break(Break::Cr));
    }

    /// Adds a forced line break, as a newline in a literal text does.
    #[inline]
    pub fn newline(&mut self) {
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_break(Break::NewLine);
            return;
        }
        self.ev(Ev::Break(Break::NewLine));
    }

    /// Adds a blank line, as [`crate::blankline`] does.
    #[inline]
    pub fn blankline(&mut self) {
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_break(Break::Blank(1));
            return;
        }
        self.ev(Ev::Break(Break::Blank(1)));
    }

    /// Adds `n` blank lines, as [`crate::blanklines`] does.
    pub fn blanklines(&mut self, n: usize) {
        if self.stack.is_empty()
            && self.base_deferred.is_empty()
            && let Base::Layout(engine) = &mut self.base
        {
            self.count += 1;
            engine.feed_break(Break::Blank(n));
            return;
        }
        self.ev(Ev::Break(Break::Blank(n)));
    }

    /// Opens an indent of `indent` spaces, as [`crate::nest`] does, up to
    /// the matching [`Sink::close`].
    pub fn open_nest(&mut self, indent: usize) {
        spaces(indent, |prefix| self.ev(Ev::Prefix(prefix)));
    }

    /// Opens a prefix for each line, as [`crate::prefixed`] does, up to the
    /// matching [`Sink::close`].
    pub fn open_prefix(&mut self, prefix: &str) {
        self.ev(Ev::Prefix(prefix));
    }

    /// Opens a region against the left margin, as [`crate::flush`] does,
    /// up to the matching [`Sink::close`].
    pub fn open_flush(&mut self) {
        self.ev(Ev::Flush);
    }

    /// Closes the last open indent, prefix or flush region.
    pub fn close(&mut self) {
        self.ev(Ev::Close);
    }

    /// Adds text that is rendered only at the start of a line, as
    /// [`crate::after_break`] does.
    pub fn after_break(&mut self, text: &str) {
        self.ev(Ev::AfterBreak(text));
    }

    /// Starts a recording: the events up to the matching [`Sink::end`] go
    /// to a new tape.
    pub fn begin(&mut self) {
        let tape = self.pool.pop().unwrap_or_default();
        self.stack.push((tape, self.count, Vec::new()));
    }

    /// Starts a recording with pre-allocated event and text capacities when
    /// no recycled tape is available in the pool.
    pub fn begin_with_capacity(&mut self, events: usize, text: usize) {
        let tape = self.pool.pop().unwrap_or_else(|| Tape {
            events: Vec::with_capacity(events),
            text: String::with_capacity(text),
            opens: Vec::new(),
            has_containers: false,
        });
        self.stack.push((tape, self.count, Vec::new()));
    }

    /// Returns `true` while events are going to a recording tape (either via
    /// [`Sink::begin`] or because the sink was created with [`Sink::recorder`]).
    #[inline(always)]
    pub fn is_recording(&self) -> bool {
        !self.stack.is_empty() || matches!(self.base, Base::Tape(_))
    }

    /// Ends the last recording and returns its tape.
    pub fn end(&mut self) -> Tape {
        match self.stack.pop() {
            Some((tape, count, _)) => {
                self.count = count;
                tape
            }
            None => Tape::default(),
        }
    }

    /// Gives a tape back for reuse by a later recording.
    pub fn recycle(&mut self, mut tape: Tape) {
        tape.clear();
        self.pool.push(tape);
    }

    /// Defers a [`Sink::cr`] until the first non-empty content event is written
    /// to the current target, avoiding tape recording when streaming nested
    /// containers. Pair with [`Sink::end_deferred_cr`].
    pub fn defer_cr(&mut self) -> DeferredCr {
        let mark = self.mark();
        let id = self.next_defer_id;
        self.next_defer_id += 1;
        self.current_deferred_mut().push(Deferred::Cr(id));
        DeferredCr { mark, id }
    }

    /// Finishes a [`Sink::defer_cr`] scope. Returns `true` if content was
    /// emitted (so the deferred `cr` ran) or `false` if nothing was emitted
    /// (cancelling the deferred `cr`).
    pub fn end_deferred_cr(&mut self, saved: DeferredCr) -> bool {
        if self.wrote_since(saved.mark) {
            true
        } else {
            let deferred = self.current_deferred_mut();
            if let Some(pos) = deferred
                .iter()
                .rposition(|item| matches!(item, Deferred::Cr(id) if *id == saved.id))
            {
                deferred.remove(pos);
            }
            false
        }
    }

    /// Replays the events of a tape.
    pub fn append(&mut self, tape: &Tape) {
        if tape.is_empty() {
            return;
        }
        self.flush_deferred();
        self.count += tape.events.len();
        if let Some((target, _, _)) = self.stack.last_mut() {
            target.extend(tape);
            return;
        }
        match &mut self.base {
            Base::Layout(engine) => engine.append(tape),
            Base::Tape(target) => target.extend(tape),
        }
    }

    /// Returns the current position, for [`Sink::wrote_since`].
    pub fn mark(&self) -> Mark {
        Mark(self.count)
    }

    /// Returns `true` when content came after `mark`: a text, a break or an
    /// after-break text. An indent or a flush region without content does
    /// not count, as [`Doc::is_empty`] does not count it.
    pub fn wrote_since(&self, mark: Mark) -> bool {
        self.count != mark.0
    }

    /// Returns `true` when the sink records events.
    pub fn is_recorder(&self) -> bool {
        matches!(self.base, Base::Tape(_))
    }

    /// Ends the layout and returns the text, or `None` when the text
    /// exceeds the byte limit or the deadline passed. A recorder gives the
    /// text of its tape without a limit.
    pub fn finish(mut self) -> Option<String> {
        while !self.stack.is_empty() {
            let tape = self.end();
            self.append(&tape);
        }
        match self.base {
            Base::Layout(engine) => engine.finish(),
            Base::Tape(tape) => Some(tape.render(None)),
        }
    }

    /// Returns the recorded tape of a recorder. A layout sink gives an
    /// empty tape.
    pub fn into_tape(mut self) -> Tape {
        while !self.stack.is_empty() {
            let tape = self.end();
            self.append(&tape);
        }
        match self.base {
            Base::Layout(_) => Tape::default(),
            Base::Tape(tape) => tape,
        }
    }
}

/// Trait abstracting single-slice vs multi-slice text payloads so
/// [`Engine::feed_text_payload`] monomorphizes the single-slice case with zero loop overhead.
trait TextPayload: Copy {
    fn len(self) -> usize;
    fn push_to(self, out: &mut String);
    fn feed_ev(self, engine: &mut Engine, width: isize);
}

#[derive(Clone, Copy)]
struct SingleText<'a>(&'a str);

impl TextPayload for SingleText<'_> {
    #[inline(always)]
    fn len(self) -> usize {
        self.0.len()
    }
    #[inline(always)]
    fn push_to(self, out: &mut String) {
        out.push_str(self.0);
    }
    #[inline]
    fn feed_ev(self, engine: &mut Engine, width: isize) {
        engine.feed(Ev::Text(&[self.0], width));
    }
}

#[derive(Clone, Copy)]
struct MultiText<'a>(&'a [&'a str], usize);

impl TextPayload for MultiText<'_> {
    #[inline(always)]
    fn len(self) -> usize {
        self.1
    }
    #[inline(always)]
    fn push_to(self, out: &mut String) {
        for part in self.0 {
            out.push_str(part);
        }
    }
    #[inline]
    fn feed_ev(self, engine: &mut Engine, width: isize) {
        engine.feed(Ev::Text(self.0, width));
    }
}

/// A register-friendly writer for runs of plain printable ASCII words and
/// breakable spaces on a live [`Sink`].
///
/// Created by [`Sink::try_fast_line`] when the sink has no active prefix,
/// look-ahead buffer, deferred breaks, or deadline. Writes words directly into
/// the underlying output buffer with exact line-length wrapping and commits
/// updated column and pending-space state back on drop.
pub struct FastLine<'a> {
    engine: &'a mut Engine,
    count: &'a mut usize,
    col: isize,
    limit: isize,
    pending_space: bool,
    orig_pending_space: bool,
    in_place: Option<(usize, isize)>,
    max_left: usize,
    written_delta: usize,
}

/// Saved state for rolling back a multi-step emission on [`FastLine`].
#[derive(Clone, Copy)]
pub struct FastLineCheckpoint {
    out_len: usize,
    col: isize,
    pending_space: bool,
    in_place: Option<(usize, isize)>,
    max_left: usize,
    written_delta: usize,
}

impl FastLine<'_> {
    /// Captures the current position so a multi-step emission can roll back
    /// atomically if a later part hits the byte limit.
    #[inline(always)]
    pub fn checkpoint(&self) -> FastLineCheckpoint {
        FastLineCheckpoint {
            out_len: self.engine.out.len(),
            col: self.col,
            pending_space: self.pending_space,
            in_place: self.in_place,
            max_left: self.max_left,
            written_delta: self.written_delta,
        }
    }

    /// Restores the writer to a previously captured [`FastLineCheckpoint`].
    #[cold]
    #[inline(never)]
    pub fn rollback(&mut self, cp: FastLineCheckpoint) {
        self.engine.out.truncate(cp.out_len);
        if let Some((space_pos, _)) = cp.in_place
            && self.in_place.is_none()
            && space_pos < self.engine.out.len()
        {
            self.engine.out.replace_range(space_pos..space_pos + 1, " ");
        }
        self.col = cp.col;
        self.pending_space = cp.pending_space;
        self.in_place = cp.in_place;
        self.max_left = cp.max_left;
        self.written_delta = cp.written_delta;
    }

    /// Returns `true` if a breakable space is pending before the next word.
    #[inline(always)]
    pub fn is_pending_space(&self) -> bool {
        self.pending_space
    }

    /// Records a breakable space to be resolved before the next word.
    #[inline(always)]
    pub fn push_space(&mut self) {
        if let Some((_, following)) = self.in_place.take() {
            self.col = self.col.wrapping_add(1).wrapping_add(following);
        }
        self.pending_space = true;
    }

    /// Writes a non-empty printable ASCII word (`width == word.len()`) that is
    /// immediately followed by a breakable space. Returns `false` without
    /// modifying state if the byte limit or column guard would be exceeded.
    #[inline]
    pub fn write_word_space(&mut self, word: &str) -> bool {
        let len = word.len();
        if (len | self.col as usize) > 1_000_000 {
            return false;
        }
        let w = len as isize;
        if let Some((space_pos, following)) = self.in_place {
            if following > 1_000_000 || len > self.max_left {
                return false;
            }
            self.engine.out.push_str(word);
            let new_following = following + w;
            if self.col + 1 + new_following > self.limit {
                self.engine
                    .out
                    .replace_range(space_pos..space_pos + 1, "\n");
                self.col = new_following;
            } else {
                self.col = self.col + 1 + new_following;
            }
            self.in_place = None;
            self.max_left -= len;
            self.written_delta += len;
            self.pending_space = true;
            return true;
        }
        let (sep, next_col) = if self.pending_space && self.col > 0 {
            if self.col + 1 + w > self.limit {
                (b'\n', w)
            } else {
                (b' ', self.col + 1 + w)
            }
        } else {
            (0, self.col + w)
        };
        let need = usize::from(sep != 0) + len;
        if need > self.max_left {
            return false;
        }
        if sep != 0 {
            self.engine.out.push(sep as char);
        }
        self.engine.out.push_str(word);
        self.col = next_col;
        self.max_left -= need;
        self.written_delta += need;
        self.pending_space = true;
        true
    }

    /// Writes a non-empty printable ASCII word (`width == word.len()`) without
    /// a following breakable space, resolving or opening an in-place wrap slot
    /// as needed. Returns `false` without modifying state if a limit would be exceeded.
    pub fn write_word_no_space(&mut self, word: &str) -> bool {
        self.write_payload_no_space(SingleText(word))
    }

    /// Writes printable ASCII parts (`width == total_len`) without a following
    /// breakable space. Returns `false` without modifying state if a limit would be exceeded.
    pub fn write_parts_no_space(&mut self, parts: &[&str], total_len: usize) -> bool {
        self.write_payload_no_space(MultiText(parts, total_len))
    }

    fn write_payload_no_space<P: TextPayload>(&mut self, payload: P) -> bool {
        let len = payload.len();
        if (len | self.col as usize) > 1_000_000 {
            return false;
        }
        let w = len as isize;
        if let Some((space_pos, following)) = self.in_place {
            if following > 1_000_000 || len > self.max_left {
                return false;
            }
            payload.push_to(&mut self.engine.out);
            let new_following = following + w;
            if self.limit < isize::MAX && self.col + 1 + new_following > self.limit {
                self.engine
                    .out
                    .replace_range(space_pos..space_pos + 1, "\n");
                self.col = new_following;
                self.in_place = None;
            } else {
                self.in_place = Some((space_pos, new_following));
            }
            self.max_left -= len;
            self.written_delta += len;
            return true;
        }
        if self.pending_space {
            if self.col > 0 {
                let need = 1 + len;
                if need > self.max_left {
                    return false;
                }
                if self.limit < isize::MAX {
                    if self.col + 1 + w > self.limit {
                        self.engine.out.push('\n');
                        payload.push_to(&mut self.engine.out);
                        self.col = w;
                    } else {
                        let space_pos = self.engine.out.len();
                        self.engine.out.push(' ');
                        payload.push_to(&mut self.engine.out);
                        self.in_place = Some((space_pos, w));
                    }
                } else {
                    self.engine.out.push(' ');
                    payload.push_to(&mut self.engine.out);
                    self.col += 1 + w;
                }
                self.pending_space = false;
                self.max_left -= need;
                self.written_delta += need;
                return true;
            }
            if len > self.max_left {
                return false;
            }
            payload.push_to(&mut self.engine.out);
            self.col = w;
            self.pending_space = false;
            self.max_left -= len;
            self.written_delta += len;
            return true;
        }
        if len > self.max_left {
            return false;
        }
        payload.push_to(&mut self.engine.out);
        self.col += w;
        self.max_left -= len;
        self.written_delta += len;
        true
    }
}

impl Drop for FastLine<'_> {
    #[inline]
    fn drop(&mut self) {
        self.engine.column = self.col;
        self.engine.in_place = self.in_place;
        if self.written_delta != 0 {
            self.engine.written += self.written_delta;
            self.engine.newlines = 0;
            *self.count += 1;
        } else if self.pending_space != self.orig_pending_space {
            *self.count += 1;
        }
        if let Some(run) = self.engine.runs.last_mut() {
            run.space = self.pending_space;
        }
    }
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
            assert_eq!(tape.to_doc(), doc, "case {case}");
            assert_eq!(
                tape.render_limited_until(width, limit, None),
                expected,
                "case {case}"
            );
            assert_eq!(tape.is_empty(), doc.is_empty());
            assert_eq!(tape.height(), doc.height(), "case {case}: {doc:?}");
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

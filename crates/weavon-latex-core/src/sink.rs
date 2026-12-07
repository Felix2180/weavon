//! Thin wrapper around [`weavon_layout_core::Sink`] that defers conditional
//! vertical (`blankline`) and horizontal (`space`) separators until the first
//! event that actually emits layout content.

use weavon_layout_core::sink::DeferredCr;
use weavon_layout_core::{Mark, Sink, Tape};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SepKind {
    Blankline,
    Space,
}

/// Token identifying a deferred blankline or space separator in [`LatexSink`].
#[derive(Clone, Copy)]
pub struct DeferredSep {
    id: u32,
}

/// LaTeX layout sink with deferred blankline and space separators.
pub struct LatexSink {
    sink: Sink,
    pending: Vec<(u32, SepKind)>,
    saved_pending: Vec<Vec<(u32, SepKind)>>,
    next_id: u32,
}

impl LatexSink {
    /// Creates a new `LatexSink` with optional wrap width and byte budget.
    pub fn new(width: Option<usize>, max_bytes: usize) -> Self {
        Self {
            sink: Sink::new(width, max_bytes),
            pending: Vec::new(),
            saved_pending: Vec::new(),
            next_id: 0,
        }
    }

    /// Creates a recording `LatexSink`.
    pub fn recorder() -> Self {
        Self {
            sink: Sink::recorder(),
            pending: Vec::new(),
            saved_pending: Vec::new(),
            next_id: 0,
        }
    }

    #[inline(always)]
    fn flush_pending(&mut self) {
        if !self.pending.is_empty() {
            self.flush_pending_slow();
        }
    }

    #[cold]
    #[inline(never)]
    fn flush_pending_slow(&mut self) {
        for (_, kind) in self.pending.drain(..) {
            match kind {
                SepKind::Blankline => self.sink.blankline(),
                SepKind::Space => self.sink.space(),
            }
        }
    }

    /// Defers a blank line until the next emitted content.
    #[inline]
    pub fn defer_blankline(&mut self) -> DeferredSep {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending.push((id, SepKind::Blankline));
        DeferredSep { id }
    }

    /// Defers a space until the next emitted content.
    #[inline]
    pub fn defer_space(&mut self) -> DeferredSep {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending.push((id, SepKind::Space));
        DeferredSep { id }
    }

    /// Cancels `sep` if nothing flushed it yet. Returns `true` if content was
    /// emitted (so the separator ran).
    #[inline]
    pub fn end_deferred_sep(&mut self, sep: DeferredSep) -> bool {
        if let Some(pos) = self.pending.iter().rposition(|&(id, _)| id == sep.id) {
            self.pending.remove(pos);
            false
        } else {
            true
        }
    }

    /// Reserves output capacity.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.sink.reserve(additional);
    }

    /// Writes `text` if non-empty.
    #[inline]
    pub fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text(text);
    }

    /// Writes multiline ASCII text with known last-line length.
    #[inline]
    pub fn text_ascii_multiline(&mut self, text: &str, last_line_len: usize) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text_ascii_multiline(text, last_line_len);
    }

    /// Writes multiple text slices if any is non-empty.
    #[inline]
    pub fn text_parts(&mut self, parts: &[&str]) {
        if parts.iter().all(|p| p.is_empty()) {
            return;
        }
        self.flush_pending();
        self.sink.text_parts(parts);
    }

    /// Writes printable single-line ASCII `text` (width == byte length) without
    /// rescanning for newlines or non-ASCII characters.
    #[inline]
    pub fn ascii(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text_sized(text, text.len());
    }

    /// Writes printable single-line ASCII `parts` (width == total byte length)
    /// without rescanning for newlines or non-ASCII characters.
    #[inline]
    pub fn ascii_parts(&mut self, parts: &[&str]) {
        let total: usize = parts.iter().map(|p| p.len()).sum();
        if total == 0 {
            return;
        }
        self.flush_pending();
        self.sink.text_parts_sized(parts, total, total);
    }

    /// Writes `text` with known display `width`.
    #[inline]
    pub fn text_sized(&mut self, text: &str, width: usize) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text_sized(text, width);
    }

    /// Writes `text` with known display `width` followed by a breakable space.
    #[inline]
    pub fn text_sized_space(&mut self, text: &str, width: usize) {
        if text.is_empty() {
            self.space();
            return;
        }
        self.flush_pending();
        self.sink.text_sized_space(text, width);
    }

    /// Flushes deferred separators and returns mutable access to the inner [`Sink`].
    #[inline]
    pub fn flush_and_sink_mut(&mut self) -> &mut Sink {
        self.flush_pending();
        &mut self.sink
    }

    /// Writes a breakable space.
    #[inline]
    pub fn space(&mut self) {
        self.flush_pending();
        self.sink.space();
    }

    /// Writes a conditional line break.
    #[inline]
    pub fn cr(&mut self) {
        self.flush_pending();
        self.sink.cr();
    }

    /// Writes an unconditional newline.
    #[inline]
    pub fn newline(&mut self) {
        self.flush_pending();
        self.sink.newline();
    }

    /// Writes a blank line.
    #[inline]
    pub fn blankline(&mut self) {
        self.flush_pending();
        self.sink.blankline();
    }

    /// Opens a nested indentation scope.
    #[inline]
    pub fn open_nest(&mut self, indent: usize) {
        self.sink.open_nest(indent);
    }

    /// Opens a flush region.
    #[inline]
    pub fn open_flush(&mut self) {
        self.flush_pending();
        self.sink.open_flush();
    }

    /// Closes the innermost layout region.
    #[inline]
    pub fn close(&mut self) {
        self.sink.close();
    }

    /// Begins recording into a sub-tape.
    #[inline]
    pub fn begin(&mut self) {
        let saved = std::mem::take(&mut self.pending);
        self.saved_pending.push(saved);
        self.sink.begin();
    }

    /// Ends recording and returns the recorded tape.
    #[inline]
    pub fn end(&mut self) -> Tape {
        self.pending = self.saved_pending.pop().unwrap_or_default();
        self.sink.end()
    }

    /// Recycles a previously recorded tape buffer.
    #[inline]
    pub fn recycle(&mut self, tape: Tape) {
        self.sink.recycle(tape);
    }

    /// Defers a carriage return.
    #[inline]
    pub fn defer_cr(&mut self) -> DeferredCr {
        self.sink.defer_cr()
    }

    /// Ends a deferred carriage return.
    #[inline]
    pub fn end_deferred_cr(&mut self, saved: DeferredCr) -> bool {
        self.sink.end_deferred_cr(saved)
    }

    /// Appends a recorded tape if non-empty.
    #[inline]
    pub fn append(&mut self, tape: &Tape) {
        if tape.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.append(tape);
    }

    /// Returns the current output mark.
    #[inline]
    pub fn mark(&self) -> Mark {
        self.sink.mark()
    }

    /// Returns whether any output was written since `mark`.
    #[inline]
    pub fn wrote_since(&self, mark: Mark) -> bool {
        self.sink.wrote_since(mark)
    }

    /// Returns whether this sink is a recorder.
    #[inline]
    pub fn is_recorder(&self) -> bool {
        self.sink.is_recorder()
    }

    /// Finishes rendering and returns the output string.
    #[inline]
    pub fn finish(self) -> Option<String> {
        self.sink.finish()
    }

    /// Consumes a recording sink and returns its tape.
    #[inline]
    pub fn into_tape(self) -> Tape {
        self.sink.into_tape()
    }
}

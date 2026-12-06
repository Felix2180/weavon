//! Thin wrapper around [`weavon_layout::Sink`] that defers conditional
//! vertical (`blankline`) and horizontal (`space`) separators until the first
//! event that actually emits layout content.

use weavon_layout::sink::DeferredCr;
use weavon_layout::{FastLine, Mark, Sink, Tape};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SepKind {
    Blankline,
    Space,
}

#[derive(Clone, Copy)]
pub(crate) struct DeferredSep {
    id: u32,
}

pub(crate) struct LatexSink {
    sink: Sink,
    pending: Vec<(u32, SepKind)>,
    saved_pending: Vec<Vec<(u32, SepKind)>>,
    next_id: u32,
}

impl LatexSink {
    pub(crate) fn new(width: Option<usize>, max_bytes: usize) -> Self {
        Self {
            sink: Sink::new(width, max_bytes),
            pending: Vec::new(),
            saved_pending: Vec::new(),
            next_id: 0,
        }
    }

    pub(crate) fn recorder() -> Self {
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

    #[inline]
    pub(crate) fn defer_blankline(&mut self) -> DeferredSep {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending.push((id, SepKind::Blankline));
        DeferredSep { id }
    }

    #[inline]
    pub(crate) fn defer_space(&mut self) -> DeferredSep {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending.push((id, SepKind::Space));
        DeferredSep { id }
    }

    /// Cancels `sep` if nothing flushed it yet. Returns `true` if content was
    /// emitted (so the separator ran).
    #[inline]
    pub(crate) fn end_deferred_sep(&mut self, sep: DeferredSep) -> bool {
        if let Some(pos) = self.pending.iter().rposition(|&(id, _)| id == sep.id) {
            self.pending.remove(pos);
            false
        } else {
            true
        }
    }

    #[inline]
    pub(crate) fn reserve(&mut self, additional: usize) {
        self.sink.reserve(additional);
    }

    #[inline]
    pub(crate) fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text(text);
    }

    #[inline]
    pub(crate) fn text_ascii_multiline(&mut self, text: &str, last_line_len: usize) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text_ascii_multiline(text, last_line_len);
    }

    #[inline]
    pub(crate) fn text_parts(&mut self, parts: &[&str]) {
        if parts.iter().all(|p| p.is_empty()) {
            return;
        }
        self.flush_pending();
        self.sink.text_parts(parts);
    }

    #[inline]
    pub(crate) fn text_sized(&mut self, text: &str, width: usize) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.text_sized(text, width);
    }

    #[inline]
    pub(crate) fn text_sized_space(&mut self, text: &str, width: usize) {
        if text.is_empty() {
            self.space();
            return;
        }
        self.flush_pending();
        self.sink.text_sized_space(text, width);
    }

    #[inline]
    pub(crate) fn try_fast_line(&mut self) -> Option<FastLine<'_>> {
        if !self.pending.is_empty() {
            return None;
        }
        self.sink.try_fast_line()
    }

    #[inline]
    pub(crate) fn space(&mut self) {
        self.flush_pending();
        self.sink.space();
    }

    #[inline]
    pub(crate) fn cr(&mut self) {
        self.flush_pending();
        self.sink.cr();
    }

    #[inline]
    pub(crate) fn newline(&mut self) {
        self.flush_pending();
        self.sink.newline();
    }

    #[inline]
    pub(crate) fn blankline(&mut self) {
        self.flush_pending();
        self.sink.blankline();
    }

    #[inline]
    pub(crate) fn open_nest(&mut self, indent: usize) {
        self.sink.open_nest(indent);
    }

    #[inline]
    pub(crate) fn open_flush(&mut self) {
        // `open_flush` is only used by code blocks, which always emit content;
        // flushing any outer blankline first keeps it outside the flush region.
        self.flush_pending();
        self.sink.open_flush();
    }

    #[inline]
    pub(crate) fn close(&mut self) {
        self.sink.close();
    }

    #[inline]
    pub(crate) fn begin(&mut self) {
        let saved = std::mem::take(&mut self.pending);
        self.saved_pending.push(saved);
        self.sink.begin();
    }

    #[inline]
    pub(crate) fn end(&mut self) -> Tape {
        self.pending = self.saved_pending.pop().unwrap_or_default();
        self.sink.end()
    }

    #[inline]
    pub(crate) fn recycle(&mut self, tape: Tape) {
        self.sink.recycle(tape);
    }

    #[inline]
    pub(crate) fn defer_cr(&mut self) -> DeferredCr {
        self.sink.defer_cr()
    }

    #[inline]
    pub(crate) fn end_deferred_cr(&mut self, saved: DeferredCr) -> bool {
        self.sink.end_deferred_cr(saved)
    }

    #[inline]
    pub(crate) fn append(&mut self, tape: &Tape) {
        if tape.is_empty() {
            return;
        }
        self.flush_pending();
        self.sink.append(tape);
    }

    #[inline]
    pub(crate) fn mark(&self) -> Mark {
        self.sink.mark()
    }

    #[inline]
    pub(crate) fn wrote_since(&self, mark: Mark) -> bool {
        self.sink.wrote_since(mark)
    }

    #[inline]
    pub(crate) fn is_recorder(&self) -> bool {
        self.sink.is_recorder()
    }

    #[inline]
    pub(crate) fn finish(self) -> Option<String> {
        self.sink.finish()
    }

    #[inline]
    pub(crate) fn into_tape(self) -> Tape {
        self.sink.into_tape()
    }
}

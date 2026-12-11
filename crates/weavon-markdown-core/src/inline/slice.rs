use super::*;

/// A UTF-8 byte window `lo..hi` of one source string. A sub-parse of a label
/// or of span contents reads the buffer of its parent by absolute byte offset,
/// with no copy and no UTF-32 conversion.
#[derive(Clone, Copy)]
pub struct Slice<'s> {
    pub all: &'s str,
    pub lo: usize,
    pub hi: usize,
}

impl<'s> Slice<'s> {
    #[inline]
    pub fn full(all: &'s str) -> Self {
        Slice {
            all,
            lo: 0,
            hi: all.len(),
        }
    }

    /// The end byte offset of the window: positions are absolute.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.hi
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.hi <= self.lo
    }

    #[inline(always)]
    pub fn bytes(&self) -> &'s [u8] {
        self.all.as_bytes()
    }

    /// Returns the byte at absolute offset `at` if inside `lo..hi`.
    #[inline(always)]
    pub fn byte(&self, at: usize) -> Option<u8> {
        if at < self.lo || at >= self.hi {
            return None;
        }
        self.all.as_bytes().get(at).copied()
    }

    /// Returns the UTF-8 character starting at absolute byte offset `at`.
    #[inline]
    pub fn char_at(&self, at: usize) -> Option<char> {
        let b = self.byte(at)?;
        if b < 0x80 {
            Some(char::from(b))
        } else {
            self.all.get(at..self.hi)?.chars().next()
        }
    }

    /// Returns the UTF-8 character immediately before absolute byte offset `at`.
    #[inline]
    pub(super) fn char_before(&self, at: usize) -> Option<char> {
        if at <= self.lo || at > self.hi {
            return None;
        }
        let b = *self.all.as_bytes().get(at - 1)?;
        if b < 0x80 {
            Some(char::from(b))
        } else {
            self.all.get(self.lo..at)?.chars().next_back()
        }
    }

    /// Advances `at` by one Unicode scalar value within the window.
    #[inline]
    pub fn next_pos(&self, at: usize) -> usize {
        match self.byte(at) {
            Some(b) if b < 0x80 => at + 1,
            Some(_) => self
                .all
                .get(at..self.hi)
                .and_then(|s| s.chars().next())
                .map_or(self.hi, |c| at + c.len_utf8()),
            None => at.saturating_add(1).min(self.hi),
        }
    }

    /// Returns the UTF-8 substring for `range` if within `lo..hi` and on
    /// character boundaries.
    #[inline]
    pub fn slice(&self, range: Range<usize>) -> Option<&'s str> {
        if range.start < self.lo || range.end > self.hi || range.start > range.end {
            return None;
        }
        self.all.get(range)
    }

    /// Returns `true` when `pat` starts at absolute byte offset `at` inside the window.
    #[inline]
    pub fn starts_with_at(&self, at: usize, pat: &str) -> bool {
        let end = at.saturating_add(pat.len());
        at >= self.lo && end <= self.hi && self.all.as_bytes().get(at..end) == Some(pat.as_bytes())
    }

    /// Rounds `idx` up to the nearest UTF-8 character boundary within `self.hi`.
    #[inline]
    pub fn ceil_char_boundary(&self, mut idx: usize) -> usize {
        idx = idx.min(self.hi);
        while idx < self.hi && !self.all.is_char_boundary(idx) {
            idx += 1;
        }
        idx
    }
}
